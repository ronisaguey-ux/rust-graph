use std::collections::{HashSet};
use std::path::Path;

use lsp_types::{Location, Position, Range};

use crate::index::{Index, Symbol};
use crate::util;

fn point(pos: Position) -> Range {
    Range {
        start: pos,
        end: pos,
    }
}

fn find_named_symbol<'a>(index: &'a Index, file: &str, name: &str) -> Option<&'a Symbol> {
    let ids = index.symbols_by_file.get(file)?;
    let mut cands: Vec<&Symbol> = ids
        .iter()
        .filter_map(|id| index.symbols_by_id.get(id))
        .filter(|s| s.name == name)
        .collect();
    if cands.is_empty() {
        return None;
    }
    cands.sort_by(|a, b| {
        let ao = !a.owner.is_empty();
        let bo = !b.owner.is_empty();
        ao.cmp(&bo)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.id.cmp(&b.id))
    });
    Some(cands[0])
}

fn resolve_cursor_symbol_id(index: &Index, file: &str, position: Position) -> Option<String> {
    // (a) symbol at cursor
    if let Some(sym) = index.symbol_at(file, position) {
        return Some(sym.id.clone());
    }

    let line1 = position.line + 1;

    // (b) import line
    if let Some(imports) = index.imports_by_file.get(file) {
        for imp in imports {
            if imp.line != line1 {
                continue;
            }
            if let Some(tf) = &imp.target {
                if !index.files_by_path.contains_key(tf) {
                    return None;
                }
                if imp.name.is_empty() {
                    return None;
                }
                if let Some(sym) = find_named_symbol(index, tf, &imp.name) {
                    return Some(sym.id.clone());
                }
                return None;
            } else {
                return None;
            }
        }
    }

    // (c) call site
    if let Some(caller) = index.enclosing_symbol(file, line1) {
        let edges = index
            .edges_by_caller
            .get(&caller.id)
            .cloned()
            .unwrap_or_default();
        let mut callees: HashSet<String> = HashSet::new();
        for edge in edges {
            if edge.line != line1 || edge.kind != "call" {
                continue;
            }
            callees.insert(edge.callee.clone());
        }
        if callees.len() == 1 {
            return callees.into_iter().next();
        }
        return None;
    }

    None
}

pub fn references(
    index: &Index,
    root: &Path,
    file: &str,
    position: Position,
    include_declaration: bool,
) -> Vec<Location> {
    let id = match resolve_cursor_symbol_id(index, file, position) {
        Some(id) => id,
        None => return Vec::new(),
    };

    let sym = match index.symbols_by_id.get(&id) {
        Some(s) => s,
        None => return Vec::new(),
    };

    let mut locations: Vec<Location> = Vec::new();

    // edges_by_callee kind=="call" -> caller location
    if let Some(edges) = index.edges_by_callee.get(&id) {
        for edge in edges {
            if edge.kind != "call" {
                continue;
            }
            if let Some(caller_sym) = index.symbols_by_id.get(&edge.caller) {
                let uri = match util::rel_to_uri(root, &caller_sym.file) {
                    Some(u) => u,
                    None => continue,
                };
                let pos = Position {
                    line: edge.line.saturating_sub(1),
                    character: 0,
                };
                locations.push(Location {
                    uri,
                    range: point(pos),
                });
            }
        }
    }

    // imports whose target==Some(symbol.file) and (name==symbol.name||alias==symbol.name||star)
    for (_f, imports) in &index.imports_by_file {
        for imp in imports {
            if imp.target.as_deref() != Some(sym.file.as_str()) {
                continue;
            }
            if !(imp.name == sym.name || imp.alias == sym.name || imp.star) {
                continue;
            }
            let uri = match util::rel_to_uri(root, &imp.file) {
                Some(u) => u,
                None => continue,
            };
            let pos = Position {
                line: imp.line.saturating_sub(1),
                character: 0,
            };
            locations.push(Location {
                uri,
                range: point(pos),
            });
        }
    }

    // include_declaration
    if include_declaration {
        if let Some(uri) = util::rel_to_uri(root, &sym.file) {
            let pos = Position {
                line: sym.line.saturating_sub(1),
                character: 0,
            };
            locations.push(Location {
                uri,
                range: point(pos),
            });
        }
    }

    // dedup by (file,line,char)
    let mut seen: HashSet<(String, u32, u32)> = HashSet::new();
    let mut deduped: Vec<Location> = Vec::new();
    for loc in locations {
        let key = (
            loc.uri.to_string(),
            loc.range.start.line,
            loc.range.start.character,
        );
        if seen.contains(&key) {
            continue;
        }
        seen.insert(key);
        deduped.push(loc);
    }

    deduped.sort_by(|a, b| {
        a.uri
            .as_str()
            .cmp(b.uri.as_str())
            .then_with(|| a.range.start.line.cmp(&b.range.start.line))
            .then_with(|| a.range.start.character.cmp(&b.range.start.character))
    });

    deduped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use lsp_types::Position;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rg-lsp-refs-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_files(dir: &PathBuf) {
        fs::write(
            dir.join("a.py"),
            "from b import thing\ndef foo():\n    return thing()\n\ndef lonely():\n    missing()\n",
        )
        .unwrap();
        fs::write(dir.join("b.py"), "def thing():\n    return 1\n").unwrap();
    }

    fn make_index(dir: &PathBuf) -> Index {
        write_files(dir);
        let graph = serde_json::json!({
            "version": 1,
            "sources": [
                {"path": "a.py", "lang": "PY", "sha256": "aaa", "bytes": 70, "lines": 6},
                {"path": "b.py", "lang": "PY", "sha256": "bbb", "bytes": 20, "lines": 2}
            ],
            "symbols": [
                {"id": "a.py:foo", "name": "foo", "owner": "", "file": "a.py", "line": 2, "end_line": 3, "kind": "function", "lang": "PY", "params": []},
                {"id": "a.py:lonely", "name": "lonely", "owner": "", "file": "a.py", "line": 5, "end_line": 6, "kind": "function", "lang": "PY", "params": []},
                {"id": "b.py:thing", "name": "thing", "owner": "", "file": "b.py", "line": 1, "end_line": 2, "kind": "function", "lang": "PY", "params": []}
            ],
            "edges": [
                {"caller": "a.py:foo", "callee": "b.py:thing", "line": 3, "kind": "call", "tag": "EXTRACTED", "strategy": "import"},
                {"caller": "a.py:lonely", "callee": "b.py:thing", "line": 6, "kind": "call", "tag": "INFERRED", "strategy": "same-file"}
            ],
            "imports": [
                {"file": "a.py", "line": 1, "module": "b", "name": "thing", "alias": "thing", "star": false, "target": "b.py", "tag": "EXTRACTED"}
            ],
            "unresolved": [
                {"caller": "a.py:lonely", "name": "missing", "line": 6, "reason": "ambiguous"}
            ]
        });
        Index::from_json_str(&serde_json::to_string(&graph).unwrap(), dir).unwrap()
    }

    #[test]
    fn references_include_declaration() {
        let dir = temp_dir("incl");
        let idx = make_index(&dir);
        let refs = references(&idx, &dir, "b.py", Position { line: 0, character: 5 }, true);
        // caller foo on line 3 (0-based 2) + declaration
        assert!(refs
            .iter()
            .any(|l| l.uri == util::rel_to_uri(&dir, "a.py").unwrap() && l.range.start.line == 2));
        assert!(refs
            .iter()
            .any(|l| l.uri == util::rel_to_uri(&dir, "b.py").unwrap() && l.range.start.line == 0));
    }

    #[test]
    fn references_without_declaration() {
        let dir = temp_dir("excl");
        let idx = make_index(&dir);
        let refs = references(&idx, &dir, "b.py", Position { line: 0, character: 5 }, false);
        assert!(refs
            .iter()
            .any(|l| l.uri == util::rel_to_uri(&dir, "a.py").unwrap() && l.range.start.line == 2));
        assert!(!refs
            .iter()
            .any(|l| l.uri == util::rel_to_uri(&dir, "b.py").unwrap()));
    }

    #[test]
    fn references_import_star() {
        let dir = temp_dir("star");
        fs::write(dir.join("a.py"), "from b import *\n").unwrap();
        fs::write(dir.join("b.py"), "def thing():\n    return 1\n").unwrap();
        let graph = serde_json::json!({
            "version": 1,
            "sources": [
                {"path":"a.py","lang":"PY","sha256":"a","bytes":1,"lines":1},
                {"path":"b.py","lang":"PY","sha256":"b","bytes":1,"lines":2}
            ],
            "symbols": [
                {"id":"b.py:thing","name":"thing","owner":"","file":"b.py","line":1,"end_line":2,"kind":"function","lang":"PY","params":[]}
            ],
            "edges": [],
            "imports": [
                {"file":"a.py","line":1,"module":"b","name":"","alias":"","star":true,"target":"b.py","tag":"EXTRACTED"}
            ],
            "unresolved": []
        });
        let idx = Index::from_json_str(&serde_json::to_string(&graph).unwrap(), &dir).unwrap();
        let refs = references(&idx, &dir, "b.py", Position { line: 0, character: 5 }, true);
        assert!(refs
            .iter()
            .any(|l| l.uri == util::rel_to_uri(&dir, "a.py").unwrap() && l.range.start.line == 0));
    }

    #[test]
    fn references_unresolved_empty() {
        let dir = temp_dir("unres");
        let idx = make_index(&dir);
        // cursor on unresolved call line -> multiple? lonely calls b.py:thing single, so resolves.
        // Use a position with no symbol/import/call unique -> empty
        let refs = references(&idx, &dir, "a.py", Position { line: 3, character: 0 }, false);
        // line 4 is blank; no symbol_at/enclosing? enclosing_symbol for line4 maybe None -> empty
        assert!(refs.is_empty());
    }

    #[test]
    fn references_ambiguous_call_site_empty() {
        let dir = temp_dir("ambig");
        fs::write(dir.join("a.py"), "def foo():\n    bar()\n").unwrap();
        let graph = serde_json::json!({
            "version": 1,
            "sources": [{"path":"a.py","lang":"PY","sha256":"a","bytes":1,"lines":2}],
            "symbols": [{"id":"a.py:foo","name":"foo","owner":"","file":"a.py","line":1,"end_line":2,"kind":"function","lang":"PY","params":[]}],
            "edges": [
                {"caller":"a.py:foo","callee":"b.py:x","line":2,"kind":"call","tag":"EXTRACTED","strategy":"s"},
                {"caller":"a.py:foo","callee":"c.py:y","line":2,"kind":"call","tag":"EXTRACTED","strategy":"s"}
            ],
            "imports": [],
            "unresolved": []
        });
        let idx = Index::from_json_str(&serde_json::to_string(&graph).unwrap(), &dir).unwrap();
        // cursor on call line 2: two distinct callees -> unresolved -> empty refs
        let refs = references(&idx, &dir, "a.py", Position { line: 1, character: 4 }, false);
        assert!(refs.is_empty());
    }

    #[test]
    fn references_import_line_resolution() {
        let dir = temp_dir("importline");
        let idx = make_index(&dir);
        // cursor on import line in a.py -> resolves to b.py:thing -> refs include callers
        let refs = references(&idx, &dir, "a.py", Position { line: 0, character: 18 }, true);
        assert!(refs
            .iter()
            .any(|l| l.uri == util::rel_to_uri(&dir, "a.py").unwrap() && l.range.start.line == 2));
    }
}
