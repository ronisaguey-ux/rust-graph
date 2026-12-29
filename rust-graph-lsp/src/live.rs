//! P5 live mode: per-file re-parse on textDocument/didChange.
//!
//! The engine's `rust-graph parse-file <path> --stdin` parses one file's bytes
//! (the unsaved buffer) with the same fact reader as a batch build. We patch
//! the in-memory index for that file only: symbols, imports and resolved
//! same-file calls. Cross-file resolution is restored by the batch rebuild on
//! save — live mode is a strict subset of batch correctness.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use lsp_types:: Position;
use serde_json::Value;

use crate::index::{CompactEdge, CompactSymbol, Candidate, FileInfo, Import, Index, NONE_STR};
use crate::position::LineIndex;

/// Apply LSP content changes (full or incremental) to the current buffer text.
pub fn apply_changes(text: &mut String, changes: &[Value]) {
    for change in changes {
        let Some(new_text) = change.get("text").and_then(Value::as_str) else {
            continue;
        };
        let range = change.get("range");
        if range.is_none() || range == Some(&Value::Null) {
            *text = new_text.to_string();
            continue;
        }
        let range = range.unwrap();
        let start = parse_pos(range.get("start"));
        let end = parse_pos(range.get("end"));
        let (Some(start), Some(end)) = (start, end) else {
            *text = new_text.to_string();
            continue;
        };
        let lines = LineIndex::new(text);
        let start_off = lines.position_to_offset(text, start).unwrap_or(text.len());
        let end_off = lines.position_to_offset(text, end).unwrap_or(text.len());
        let (start_off, end_off) = if start_off <= end_off {
            (start_off, end_off)
        } else {
            (end_off, start_off)
        };
        if text.is_char_boundary(start_off) && text.is_char_boundary(end_off) {
            text.replace_range(start_off..end_off, new_text);
        } else {
            *text = new_text.to_string();
        }
    }
}

fn parse_pos(value: Option<&Value>) -> Option<Position> {
    let v = value?;
    let line = v.get("line").and_then(Value::as_u64)? as u32;
    let character = v.get("character").and_then(Value::as_u64)? as u32;
    Some(Position { line, character })
}

/// Resolve the graph binary the same way the watcher does.
pub fn resolve_graph_bin(graph_bin: Option<&Path>) -> PathBuf {
    if let Some(bin) = graph_bin {
        return bin.to_path_buf();
    }
    if let Ok(v) = std::env::var("RUST_GRAPH_BIN") {
        if !v.trim().is_empty() {
            return PathBuf::from(v);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join("rust-graph");
            if sibling.is_file() {
                return sibling;
            }
        }
    }
    PathBuf::from("rust-graph")
}

/// Parse one unsaved buffer through the engine and return its JSON object.
pub fn parse_one_file(root: &Path, graph_bin: &Path, rel: &str, text: &str) -> Result<Value, String> {
    let abs = root.join(rel);
    let mut child = Command::new(graph_bin)
        .arg("parse-file")
        .arg(&abs)
        .arg("--stdin")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("spawn {} parse-file: {e}", graph_bin.display()))?;
    {
        let stdin = child.stdin.as_mut().ok_or_else(|| "parse-file stdin unavailable".to_string())?;
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("write stdin: {e}"))?;
    }
    let output = child.wait_with_output().map_err(|e| format!("wait parse-file: {e}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!("parse-file failed ({}): {}", output.status, stderr.trim()));
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("parse-file output is not JSON: {e}"))
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn u32_field(v: &Value, key: &str) -> u32 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0) as u32
}

/// Replace one file's symbols, imports and same-file call edges in the index
/// with the freshly parsed facts. Never panics on missing optional fields.
pub fn patch_index_from_parse(index: &mut Index, rel: &str, live_text: &str, parsed: &Value) -> Result<(), String> {
    let rel_id = index.pool.intern(rel);
    let old_id_sids: std::collections::HashSet<u32> = index
        .symbol_indices_in_file(rel)
        .iter()
        .map(|&idx| index.symbols[idx as usize].id)
        .collect();
    let old_id_strs: std::collections::HashSet<String> = old_id_sids
        .iter()
        .map(|&sid| index.s(sid).to_string())
        .collect();

    // Remove old symbols and edges originating from old symbols in this file.
    index.symbols.retain(|s| s.file != rel_id);
    index.edges.retain(|e| !old_id_sids.contains(&e.caller));

    // Drop unresolved candidates whose caller was in the old file set.
    index.unresolved_by_name.retain(|_, cands| {
        cands.retain(|c| !old_id_strs.contains(&c.caller));
        !cands.is_empty()
    });

    let tag = str_field(parsed, "tag");
    let mut new_sym_info: Vec<(u32, String, String)> = Vec::new();
    let mut new_id_set: std::collections::HashSet<u32> = std::collections::HashSet::new();
    if let Some(symbols) = parsed.get("symbols").and_then(Value::as_array) {
        for row in symbols {
            let id = str_field(row, "id");
            if id.is_empty() {
                continue;
            }
            let id_s = index.pool.intern(&id);
            let name = str_field(row, "name");
            let name_s = index.pool.intern(&name);
            let owner = str_field(row, "owner");
            let owner_s = index.pool.intern(&owner);
            let kind = str_field(row, "kind");
            let kind_s = index.intern_sym_kind(&kind);
            let lang = {
                let l = str_field(row, "lang");
                if l.is_empty() { tag.clone() } else { l }
            };
            let lang_s = index.intern_sym_lang(&lang);
            let params: Vec<String> = row
                .get("params")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
                .unwrap_or_default();
            let (params_start, params_len) = index.push_params(&params);
            let signature = row
                .get("signature")
                .and_then(Value::as_str)
                .map(|s| index.pool.intern(s))
                .unwrap_or(NONE_STR);
            let doc = row
                .get("doc")
                .and_then(Value::as_str)
                .map(|s| index.pool.intern(s))
                .unwrap_or(NONE_STR);
            let return_type = row
                .get("return_type")
                .and_then(Value::as_str)
                .map(|s| index.pool.intern(s))
                .unwrap_or(NONE_STR);

            // Replace if duplicate id appears in parsed output.
            if new_id_set.contains(&id_s) {
                index.symbols.retain(|s| s.id != id_s);
                new_sym_info.retain(|(sid, _, _)| *sid != id_s);
            }
            index.symbols.push(CompactSymbol {
                id: id_s,
                name: name_s,
                owner: owner_s,
                file: rel_id,
                line: u32_field(row, "line"),
                end_line: u32_field(row, "end_line"),
                kind: kind_s,
                lang: lang_s,
                params_start,
                params_len,
                signature,
                doc,
                return_type,
            });
            new_id_set.insert(id_s);
            new_sym_info.push((id_s, id, name));
        }
    }

    // Imports: replace for this file. Targets stay None — cross-file resolution
    // is the batch build's job, restored on save.
    let mut imports = Vec::new();
    if let Some(rows) = parsed.get("imports").and_then(Value::as_array) {
        for row in rows {
            imports.push(Import {
                file: rel.to_string(),
                line: u32_field(row, "line"),
                module: str_field(row, "module"),
                name: str_field(row, "name"),
                alias: str_field(row, "alias"),
                star: row.get("star").and_then(Value::as_bool).unwrap_or(false),
                target: row.get("target").and_then(Value::as_str).map(|s| s.to_string()),
                tag: {
                    let t = str_field(row, "tag");
                    if t.is_empty() { "EXTRACTED".to_string() } else { t }
                },
            });
        }
    }
    index.imports_by_file.insert(rel.to_string(), imports);

    // Same-file call resolution: conservative unique exact-name match.
    let call_kind = index.intern_edge_kind("call");
    let inferred_tag = index.intern_edge_tag("INFERRED");
    let live_strategy = index.intern_edge_strategy("live");
    if let Some(calls) = parsed.get("calls").and_then(Value::as_array) {
        for call in calls {
            let caller = str_field(call, "caller");
            let Some(caller_sid) = index.pool.get_id(&caller) else {
                continue;
            };
            if !new_id_set.contains(&caller_sid) {
                continue;
            }
            let path = str_field(call, "name");
            let line = u32_field(call, "line");
            let leaf = path.rsplit('.').next().unwrap_or(&path);
            let candidates: Vec<u32> = new_sym_info
                .iter()
                .filter(|(_, _, name)| name == leaf || name == &path)
                .map(|(sid, _, _)| *sid)
                .collect();
            if candidates.len() == 1 {
                index.edges.push(CompactEdge {
                    caller: caller_sid,
                    callee: candidates[0],
                    line,
                    kind: call_kind,
                    tag: inferred_tag,
                    strategy: live_strategy,
                });
            } else if candidates.is_empty() {
                let entry = index
                    .unresolved_by_name
                    .entry(leaf.to_string())
                    .or_default();
                if !entry.iter().any(|c| c.caller == caller && c.line == line) {
                    entry.push(Candidate {
                        caller,
                        name: leaf.to_string(),
                        line,
                        reason: "live-unresolved".to_string(),
                    });
                }
            }
        }
    }

    // Update the file line table and error counts from live text.
    let lines = LineIndex::new(live_text);
    let recoveries = u32_field(parsed, "recoveries");
    let deep_errors = u32_field(parsed, "deep_errors");
    match index.files_by_path.get_mut(rel) {
        Some(info) => {
            info.lines = lines;
            info.recoveries = recoveries;
            info.deep_errors = deep_errors;
            if !tag.is_empty() {
                info.lang = tag;
            }
        }
        None => {
            index.files_by_path.insert(
                rel.to_string(),
                FileInfo {
                    path: rel.to_string(),
                    sha256: String::new(),
                    lang: tag,
                    lines,
                    recoveries,
                    deep_errors,
                },
            );
        }
    }

    index.rebuild_indices();
    Ok(())
}

/// Apply an incremental keystroke edit to the buffer and patch the index.
pub fn live_change(
    index: &mut Index,
    root: &Path,
    graph_bin: &Path,
    rel: &str,
    text: &mut String,
    changes: &[Value],
) -> Result<(), String> {
    apply_changes(text, changes);
    let parsed = parse_one_file(root, graph_bin, rel, text)?;
    patch_index_from_parse(index, rel, text, &parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn apply_incremental_change_replaces_range() {
        let mut text = "abc\ndef\n".to_string();
        apply_changes(
            &mut text,
            &[json!({"range": {"start": {"line": 0, "character": 1}, "end": {"line": 0, "character": 2}}, "text": "XY"})],
        );
        assert_eq!(text, "aXYc\ndef\n");
    }

    #[test]
    fn apply_full_change_replaces_text() {
        let mut text = "old".to_string();
        apply_changes(&mut text, &[json!({"text": "new"})]);
        assert_eq!(text, "new");
    }

    #[test]
    fn patch_replaces_symbols_and_resolves_calls() {
        let dir = std::env::temp_dir().join(format!("rg-lsp-live-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut index = Index::empty(&dir);
        let parsed = json!({
            "path": "a.py",
            "tag": "PY",
            "lines": 4,
            "symbols": [
                {"id": "a.py:foo", "name": "foo", "owner": "", "file": "a.py", "line": 1, "end_line": 2, "kind": "function", "lang": "PY", "params": ["x"]},
                {"id": "a.py:bar", "name": "bar", "owner": "", "file": "a.py", "line": 3, "end_line": 4, "kind": "function", "lang": "PY", "params": []}
            ],
            "imports": [],
            "calls": [{"caller": "a.py:foo", "name": "bar", "line": 2}]
        });
        patch_index_from_parse(&mut index, "a.py", "def foo(x):\n    return bar(x)\n\ndef bar():\n    pass\n", &parsed).unwrap();
        assert_eq!(index.symbol_count(), 2);
        let edges: Vec<_> = index.edges_from("a.py:foo").collect();
        assert_eq!(edges.len(), 1);
        assert_eq!(index.s(edges[0].callee), "a.py:bar");
        assert_eq!(index.edge_tag(edges[0].tag), "INFERRED");
        assert_eq!(index.edges_to("a.py:bar").len(), 1);

        // A second patch removes foo's edge and renames bar.
        let parsed2 = json!({
            "path": "a.py",
            "tag": "PY",
            "lines": 2,
            "symbols": [{"id": "a.py:baz", "name": "baz", "owner": "", "file": "a.py", "line": 1, "end_line": 2, "kind": "function", "lang": "PY", "params": []}],
            "imports": [],
            "calls": []
        });
        patch_index_from_parse(&mut index, "a.py", "def baz():\n    pass\n", &parsed2).unwrap();
        assert_eq!(index.symbol_count(), 1);
        assert!(index.symbol_indices_by_name("foo").is_empty());
        assert!(!index.symbol_indices_by_name("baz").is_empty());
        assert_eq!(index.edges_to("a.py:bar").len(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
