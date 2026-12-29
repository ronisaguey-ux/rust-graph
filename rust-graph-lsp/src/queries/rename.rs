use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;

use lsp_types::{Position, Range, TextEdit, Uri, WorkspaceEdit};

use crate::index::{CompactSymbol, Index};
use crate::position::LineIndex;
use crate::util::rel_to_uri;

/// Resolve the symbol id under the cursor: declaration, import, or unique call target.
pub fn resolve_symbol_id(index: &Index, file: &str, position: Position) -> Option<String> {
    if let Some(sym) = index.symbol_at(file, position) {
        return Some(index.s(sym.id).to_string());
    }

    let line1 = position.line + 1;

    // Import line: target file + matching imported symbol name.
    if let Some(imports) = index.imports_by_file.get(file) {
        for imp in imports {
            if imp.line != line1 {
                continue;
            }
            let Some(target) = imp.target.as_deref() else {
                continue;
            };
            let idxs = index.symbol_indices_in_file(target);
            if idxs.is_empty() {
                continue;
            }
            let mut wanted = Vec::new();
            if !imp.name.is_empty() {
                wanted.push(imp.name.as_str());
            }
            if !imp.alias.is_empty() {
                wanted.push(imp.alias.as_str());
            }
            for &sym_idx in idxs {
                let sym = &index.symbols[sym_idx as usize];
                if wanted.iter().any(|w| *w == index.s(sym.name)) {
                    return Some(index.s(sym.id).to_string());
                }
            }
        }
    }

    // Call site: enclosing symbol's call edges on this line, unique callee only.
    if let Some(enc) = index.enclosing_symbol(file, line1) {
        let mut callees = BTreeSet::new();
        for edge in index.edges_from_id(enc.id) {
            if index.edge_kind(edge.kind) == "call" && edge.line == line1 {
                callees.insert(index.s(edge.callee).to_string());
            }
        }
        if callees.len() == 1 {
            return callees.into_iter().next();
        }
    }

    None
}

pub fn prepare_rename(
    index: &Index,
    root: &Path,
    file: &str,
    position: Position,
) -> Result<Range, String> {
    let Some(symbol_id) = resolve_symbol_id(index, file, position) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };
    let Some(symbol) = index.symbol(&symbol_id) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };

    check_soundness(index, root, symbol)?;

    let sym_file = index.s(symbol.file);
    let sym_name = index.s(symbol.name);
    let text = fs::read_to_string(root.join(sym_file))
        .map_err(|_| format!("Cannot rename: cannot read {sym_file}"))?;
    let lines = LineIndex::new(&text);
    let spans = token_offsets_on_line(&lines, &text, symbol.line, sym_name);
    let Some((start, end)) = spans.first().copied() else {
        return Err("Cannot rename: declaration span not found".to_string());
    };
    let range = range_from_offsets(&lines, &text, start, end)
        .ok_or_else(|| "Cannot rename: declaration span not found".to_string())?;
    Ok(range)
}

pub fn rename(
    index: &Index,
    root: &Path,
    file: &str,
    position: Position,
    new_name: &str,
) -> Result<WorkspaceEdit, String> {
    if !is_valid_identifier(new_name) {
        return Err(format!("Cannot rename: invalid identifier '{new_name}'"));
    }

    let Some(symbol_id) = resolve_symbol_id(index, file, position) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };
    let Some(symbol) = index.symbol(&symbol_id) else {
        return Err("Cannot rename: no resolved symbol at cursor".to_string());
    };

    check_soundness(index, root, symbol)?;

    let sym_file = index.s(symbol.file);
    let sym_name = index.s(symbol.name);
    let mut map: HashMap<Uri, Vec<TextEdit>> = HashMap::new();

    // Declaration edit.
    {
        let text = fs::read_to_string(root.join(sym_file))
            .map_err(|_| format!("Cannot rename: cannot read {sym_file}"))?;
        let lines = LineIndex::new(&text);
        let spans = token_offsets_on_line(&lines, &text, symbol.line, sym_name);
        if spans.is_empty() {
            return Err("Cannot rename: declaration span not found".to_string());
        }
        let uri = rel_to_uri(root, sym_file)
            .ok_or_else(|| format!("Cannot rename: cannot build URI for {sym_file}"))?;
        add_spans(&mut map, uri, &lines, &text, &spans, new_name)?;
    }

    // Call-site edits for extracted call edges.
    for edge in index.edges_to_id(symbol.id) {
        if index.edge_kind(edge.kind) != "call" || index.edge_tag(edge.tag) != "EXTRACTED" {
            continue;
        }
        let caller_file = index
            .symbol_by_str_id(edge.caller)
            .map(|s| index.s(s.file).to_string())
            .unwrap_or_else(|| caller_file_fallback(index.s(edge.caller)));

        let text = fs::read_to_string(root.join(&caller_file)).map_err(|_| {
            format!(
                "Cannot rename: reference span not found at {}:{}",
                caller_file, edge.line
            )
        })?;
        let lines = LineIndex::new(&text);
        let spans = token_offsets_on_line(&lines, &text, edge.line, sym_name);
        if spans.is_empty() {
            return Err(format!(
                "Cannot rename: reference span not found at {}:{}",
                caller_file, edge.line
            ));
        }
        let uri = rel_to_uri(root, &caller_file)
            .ok_or_else(|| format!("Cannot rename: cannot build URI for {caller_file}"))?;
        add_spans(&mut map, uri, &lines, &text, &spans, new_name)?;
    }

    // Import edits for extracted imports of this symbol.
    for imports in index.imports_by_file.values() {
        for imp in imports {
            if imp.target.as_deref() != Some(sym_file) {
                continue;
            }
            if imp.name != sym_name && imp.alias != sym_name {
                continue;
            }
            if imp.tag != "EXTRACTED" {
                continue;
            }
            if imp.file == sym_file {
                continue;
            }
            let imported_name = if !imp.alias.is_empty() {
                imp.alias.as_str()
            } else {
                imp.name.as_str()
            };
            let text = fs::read_to_string(root.join(&imp.file)).map_err(|_| {
                format!(
                    "Cannot rename: import span not found at {}:{}",
                    imp.file, imp.line
                )
            })?;
            let lines = LineIndex::new(&text);
            let spans = token_offsets_on_line(&lines, &text, imp.line, imported_name);
            if spans.is_empty() {
                return Err(format!(
                    "Cannot rename: import span not found at {}:{}",
                    imp.file, imp.line
                ));
            }
            let uri = rel_to_uri(root, &imp.file)
                .ok_or_else(|| format!("Cannot rename: cannot build URI for {}", imp.file))?;
            add_spans(&mut map, uri, &lines, &text, &spans, new_name)?;
        }
    }

    // Sort and dedup edits per file.
    for edits in map.values_mut() {
        edits.sort_by(|a, b| {
            (
                a.range.start.line,
                a.range.start.character,
                a.range.end.line,
                a.range.end.character,
            )
                .cmp(&(
                    b.range.start.line,
                    b.range.start.character,
                    b.range.end.line,
                    b.range.end.character,
                ))
        });
        edits.dedup_by(|a, b| a.range == b.range);
    }

    Ok(WorkspaceEdit {
        changes: Some(map),
        document_changes: None,
        change_annotations: None,
    })
}

fn check_soundness(index: &Index, root: &Path, symbol: &CompactSymbol) -> Result<(), String> {
    let sym_file = index.s(symbol.file);
    let sym_name = index.s(symbol.name);

    // Rule 3: no inferred call edges to this symbol.
    let mut inferred_edges = 0usize;
    for edge in index.edges_to_id(symbol.id) {
        if index.edge_kind(edge.kind) == "call" && index.edge_tag(edge.tag) != "EXTRACTED" {
            inferred_edges += 1;
        }
    }
    if inferred_edges > 0 {
        return Err(format!(
            "Cannot rename: {inferred_edges} inferred references; rename refused for safety"
        ));
    }

    // Rule 4: no unresolved candidates sharing the name.
    if let Some(cands) = index.unresolved_by_name.get(sym_name) {
        if !cands.is_empty() {
            return Err(format!(
                "Cannot rename: {} unresolved candidates share this name; rename refused for safety",
                cands.len()
            ));
        }
    }

    // Rule 5: all relevant imports must be extracted.
    let mut inferred_imports = 0usize;
    for imports in index.imports_by_file.values() {
        for imp in imports {
            if imp.target.as_deref() != Some(sym_file) {
                continue;
            }
            if imp.name != sym_name && imp.alias != sym_name {
                continue;
            }
            if imp.tag != "EXTRACTED" {
                inferred_imports += 1;
            }
        }
    }
    if inferred_imports > 0 {
        return Err(format!(
            "Cannot rename: {inferred_imports} inferred imports; rename refused for safety"
        ));
    }

    // Rule 7: refuse if a relevant source file mentions the name as a string literal.
    let mut relevant: BTreeSet<String> = BTreeSet::new();
    relevant.insert(sym_file.to_string());
    for edge in index.edges_to_id(symbol.id) {
        if let Some(caller_sym) = index.symbol_by_str_id(edge.caller) {
            relevant.insert(index.s(caller_sym.file).to_string());
        }
    }
    for imports in index.imports_by_file.values() {
        for imp in imports {
            if imp.target.as_deref() != Some(sym_file) {
                continue;
            }
            if imp.name != sym_name && imp.alias != sym_name {
                continue;
            }
            relevant.insert(imp.file.clone());
        }
    }
    let quoted = format!("\"{sym_name}\"");
    for path in index.files_by_path.keys() {
        if !relevant.contains(path) {
            continue;
        }
        let text = fs::read_to_string(root.join(path)).unwrap_or_default();
        if text.contains(&quoted) {
            return Err(format!(
                "Cannot rename: string literal mentions {sym_name}; rename refused for safety"
            ));
        }
    }

    Ok(())
}

fn caller_file_fallback(caller: &str) -> String {
    match caller.rsplit_once(':') {
        Some((before, _)) => before.to_string(),
        None => caller.to_string(),
    }
}

fn is_valid_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn line_content<'a>(lines: &LineIndex, text: &'a str, line1: u32) -> Option<&'a str> {
    let line0 = line1.checked_sub(1)?;
    if line0 >= lines.line_count() {
        return None;
    }
    let start = lines.line_start(line0)?;
    let end_raw = if ((line0 + 1) as usize) < lines.line_count() as usize {
        lines.line_start(line0 + 1)?
    } else {
        text.len()
    };
    let bytes = text.as_bytes();
    let mut end = end_raw;
    if end > start && end <= bytes.len() && bytes[end - 1] == b'\n' {
        end -= 1;
        if end > start && bytes[end - 1] == b'\r' {
            end -= 1;
        }
    }
    if start > end
        || end > text.len()
        || !text.is_char_boundary(start)
        || !text.is_char_boundary(end)
    {
        return None;
    }
    Some(&text[start..end])
}

fn find_token_ranges(content: &str, name: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if name.is_empty() {
        return out;
    }
    let mut search_from = 0usize;
    while search_from <= content.len() {
        let Some(rel) = content[search_from..].find(name) else {
            break;
        };
        let start = search_from + rel;
        let end = start + name.len();
        let before_ok = content[..start]
            .chars()
            .next_back()
            .map_or(true, |c| !is_ident_char(c));
        let after_ok = content[end..]
            .chars()
            .next()
            .map_or(true, |c| !is_ident_char(c));
        if before_ok && after_ok {
            out.push((start, end));
        }
        let step = content[start..]
            .chars()
            .next()
            .map(|c| c.len_utf8())
            .unwrap_or(1);
        search_from = start + step;
    }
    out
}

fn token_offsets_on_line(
    lines: &LineIndex,
    text: &str,
    line1: u32,
    name: &str,
) -> Vec<(usize, usize)> {
    let Some(content) = line_content(lines, text, line1) else {
        return Vec::new();
    };
    let Some(line0) = line1.checked_sub(1) else {
        return Vec::new();
    };
    let Some(base) = lines.line_start(line0) else {
        return Vec::new();
    };
    find_token_ranges(content, name)
        .into_iter()
        .map(|(s, e)| (base + s, base + e))
        .collect()
}

fn range_from_offsets(
    lines: &LineIndex,
    text: &str,
    start: usize,
    end: usize,
) -> Option<Range> {
    let s = lines.offset_to_position(text, start)?;
    let e = lines.offset_to_position(text, end)?;
    Some(Range { start: s, end: e })
}

fn add_spans(
    map: &mut HashMap<Uri, Vec<TextEdit>>,
    uri: Uri,
    lines: &LineIndex,
    text: &str,
    spans: &[(usize, usize)],
    new_name: &str,
) -> Result<(), String> {
    for &(start, end) in spans {
        let range = range_from_offsets(lines, text, start, end)
            .ok_or_else(|| "Cannot rename: invalid span".to_string())?;
        map.entry(uri.clone()).or_default().push(TextEdit {
            range,
            new_text: new_name.to_string(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static COUNTER: AtomicUsize = AtomicUsize::new(0);

    fn tmpdir(name: &str) -> PathBuf {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!(
            "rg-rename-{}-{}-{}",
            name,
            std::process::id(),
            n
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    const A_PY: &str = "def foo():\n    return 1\n";

    fn b_py_normal() -> &'static str {
        "from a import foo\n\ndef bar():\n    return foo()\n"
    }

    fn b_py_string_literal() -> &'static str {
        "from a import foo\n\ndef bar():\n    s = \"foo\"; return foo()\n"
    }

    fn base_json(edge_tag: &str, extra_unresolved: bool) -> String {
        let unresolved = if extra_unresolved {
            r#","unresolved":[{"caller":"b.py:bar:3","name":"foo","line":4,"reason":"ambiguous"}]"#
        } else {
            r#","unresolved":[]"#
        };
        format!(
            r#"{{
                "sources":[
                    {{"path":"a.py","lang":"python","sha256":"aaa"}},
                    {{"path":"b.py","lang":"python","sha256":"bbb"}}
                ],
                "symbols":[
                    {{"id":"a.py:foo:1","name":"foo","owner":"","file":"a.py","line":1,"end_line":2,"kind":"function","lang":"python","params":[]}},
                    {{"id":"b.py:bar:3","name":"bar","owner":"","file":"b.py","line":3,"end_line":4,"kind":"function","lang":"python","params":[]}}
                ],
                "edges":[
                    {{"caller":"b.py:bar:3","callee":"a.py:foo:1","line":4,"kind":"call","tag":"{edge_tag}","strategy":"exact"}}
                ],
                "imports":[
                    {{"file":"b.py","line":1,"module":"a","name":"foo","alias":"","star":false,"target":"a.py","tag":"EXTRACTED"}}
                ]
                {unresolved}
            }}"#
        )
    }

    fn setup(name: &str, b_py: &str, json: &str) -> (PathBuf, Index) {
        let root = tmpdir(name);
        fs::write(root.join("a.py"), A_PY).unwrap();
        fs::write(root.join("b.py"), b_py).unwrap();
        let idx = Index::from_json_str(json, &root).unwrap();
        (root, idx)
    }

    fn decl_pos() -> Position {
        Position {
            line: 0,
            character: 4,
        }
    }

    #[test]
    fn successful_rename_edits_declaration_caller_import() {
        let (root, idx) = setup("ok", b_py_normal(), &base_json("EXTRACTED", false));
        let edit = rename(&idx, &root, "a.py", decl_pos(), "baz").unwrap();
        let changes = edit.changes.expect("changes");
        let a_uri = rel_to_uri(&root, "a.py").unwrap();
        let b_uri = rel_to_uri(&root, "b.py").unwrap();
        let a_edits = changes.get(&a_uri).expect("a.py edits");
        assert_eq!(a_edits.len(), 1);
        assert_eq!(
            a_edits[0].range,
            Range {
                start: Position {
                    line: 0,
                    character: 4
                },
                end: Position {
                    line: 0,
                    character: 7
                }
            }
        );
        assert_eq!(a_edits[0].new_text, "baz");

        let b_edits = changes.get(&b_uri).expect("b.py edits");
        // import line (line 0) + call line (line 3)
        assert_eq!(b_edits.len(), 2);
        assert_eq!(b_edits[0].range.start.line, 0);
        assert_eq!(b_edits[1].range.start.line, 3);
        assert!(b_edits.iter().all(|e| e.new_text == "baz"));

        let prep = prepare_rename(&idx, &root, "a.py", decl_pos()).unwrap();
        assert_eq!(prep.start, Position { line: 0, character: 4 });
        assert_eq!(prep.end, Position { line: 0, character: 7 });
    }

    #[test]
    fn inferred_edge_refused() {
        let (root, idx) = setup("inferred", b_py_normal(), &base_json("INFERRED", false));
        let prep = prepare_rename(&idx, &root, "a.py", decl_pos()).unwrap_err();
        assert!(prep.contains("1 inferred"), "got: {prep}");
        let ren = rename(&idx, &root, "a.py", decl_pos(), "baz").unwrap_err();
        assert!(ren.contains("1 inferred"), "got: {ren}");
    }

    #[test]
    fn unresolved_candidate_refused() {
        let (root, idx) = setup("unresolved", b_py_normal(), &base_json("EXTRACTED", true));
        let prep = prepare_rename(&idx, &root, "a.py", decl_pos()).unwrap_err();
        assert!(prep.contains("unresolved"), "got: {prep}");
        let ren = rename(&idx, &root, "a.py", decl_pos(), "baz").unwrap_err();
        assert!(ren.contains("unresolved"), "got: {ren}");
    }

    #[test]
    fn string_literal_in_caller_refused() {
        let (root, idx) = setup(
            "stringlit",
            b_py_string_literal(),
            &base_json("EXTRACTED", false),
        );
        let prep = prepare_rename(&idx, &root, "a.py", decl_pos()).unwrap_err();
        assert!(prep.contains("string literal"), "got: {prep}");
        let ren = rename(&idx, &root, "a.py", decl_pos(), "baz").unwrap_err();
        assert!(ren.contains("string literal"), "got: {ren}");
    }

    #[test]
    fn unresolved_cursor_position_err() {
        let (root, idx) = setup("nocursor", b_py_normal(), &base_json("EXTRACTED", false));
        let pos = Position {
            line: 40,
            character: 0,
        };
        let prep = prepare_rename(&idx, &root, "a.py", pos).unwrap_err();
        assert_eq!(prep, "Cannot rename: no resolved symbol at cursor");
        let ren = rename(&idx, &root, "a.py", pos, "baz").unwrap_err();
        assert_eq!(ren, "Cannot rename: no resolved symbol at cursor");
    }
}
