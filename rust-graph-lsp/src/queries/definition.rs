use std::collections::HashSet;
use std::path::Path;

use lsp_types::{LocationLink, Position, Range};

use crate::index::Index;
use crate::util;

fn point(pos: Position) -> Range {
    Range {
        start: pos,
        end: pos,
    }
}

pub fn definition(index: &Index, root: &Path, file: &str, position: Position) -> Vec<LocationLink> {
    // 1. Import line.
    if let Some(imports) = index.imports_by_file.get(file) {
        for imp in imports {
            if imp.line != position.line + 1 {
                continue;
            }
            if let Some(tf) = &imp.target {
                if !index.files_by_path.contains_key(tf) {
                    continue;
                }
                if !imp.name.is_empty() {
                    if let Some(sym) = index.find_named_symbol(tf, &imp.name) {
                        let uri = match util::rel_to_uri(root, tf) {
                            Some(u) => u,
                            None => continue,
                        };
                        let lines = index.files_by_path.get(tf).map(|fi| fi.lines.clone()).unwrap_or_default();
                        return vec![LocationLink {
                            origin_selection_range: None,
                            target_uri: uri,
                            target_range: lines.range_for_lines(sym.line, sym.end_line),
                            target_selection_range: point(lines.line_position(sym.line)),
                        }];
                    }
                    continue;
                } else {
                    let uri = match util::rel_to_uri(root, tf) {
                        Some(u) => u,
                        None => continue,
                    };
                    let lines = index.files_by_path.get(tf).map(|fi| fi.lines.clone()).unwrap_or_default();
                    return vec![LocationLink {
                        origin_selection_range: None,
                        target_uri: uri,
                        target_range: lines.range_for_lines(1, 1),
                        target_selection_range: point(Position {
                            line: 0,
                            character: 0,
                        }),
                    }];
                }
            }
            // target unknown: skip
        }
    }

    // 2. Definition at cursor.
    if let Some(sym) = index.symbol_at(file, position) {
        let sym_file = index.s(sym.file);
        let uri = match util::rel_to_uri(root, sym_file) {
            Some(u) => u,
            None => return Vec::new(),
        };
        let lines = index.files_by_path.get(sym_file).map(|fi| fi.lines.clone()).unwrap_or_default();
        return vec![LocationLink {
            origin_selection_range: None,
            target_uri: uri,
            target_range: lines.range_for_lines(sym.line, sym.end_line),
            target_selection_range: point(lines.line_position(sym.line)),
        }];
    }

    // 3. Call site.
    let line1 = position.line + 1;
    if let Some(caller) = index.enclosing_symbol(file, line1) {
        let mut out = Vec::new();
        let mut seen: HashSet<(u32, u32)> = HashSet::new();
        for edge in index.edges_from_id(caller.id) {
            if edge.line != line1 || index.edge_kind(edge.kind) != "call" {
                continue;
            }
            if let Some(target_sym) = index.symbol_by_str_id(edge.callee) {
                let key = (target_sym.file, target_sym.line);
                if !seen.insert(key) {
                    continue;
                }
                let tf = index.s(target_sym.file);
                let uri = match util::rel_to_uri(root, tf) {
                    Some(u) => u,
                    None => continue,
                };
                let lines = index
                    .files_by_path
                    .get(tf)
                    .map(|fi| fi.lines.clone())
                    .unwrap_or_default();
                out.push(LocationLink {
                    origin_selection_range: None,
                    target_uri: uri,
                    target_range: lines.range_for_lines(target_sym.line, target_sym.end_line),
                    target_selection_range: point(lines.line_position(target_sym.line)),
                });
            }
        }
        return out;
    }

    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use lsp_types::Position;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rg-lsp-def-{}-{}", name, std::process::id()));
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
                {"caller": "a.py:foo", "callee": "b.py:thing", "line": 3, "kind": "call", "tag": "EXTRACTED", "strategy": "import"}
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
    fn definition_call_site() {
        let dir = temp_dir("call");
        let idx = make_index(&dir);
        let links = definition(&idx, &dir, "a.py", Position { line: 2, character: 11 });
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target_uri, util::rel_to_uri(&dir, "b.py").unwrap());
        assert_eq!(links[0].target_selection_range.start.line, 0);
    }

    #[test]
    fn definition_at_cursor() {
        let dir = temp_dir("own");
        let idx = make_index(&dir);
        let links = definition(&idx, &dir, "a.py", Position { line: 1, character: 4 });
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target_uri, util::rel_to_uri(&dir, "a.py").unwrap());
        assert_eq!(links[0].target_selection_range.start.line, 1);
    }

    #[test]
    fn definition_import_line() {
        let dir = temp_dir("import");
        let idx = make_index(&dir);
        let links = definition(&idx, &dir, "a.py", Position { line: 0, character: 18 });
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].target_uri, util::rel_to_uri(&dir, "b.py").unwrap());
    }

    #[test]
    fn definition_unresolved_empty() {
        let dir = temp_dir("unresolved");
        let idx = make_index(&dir);
        let links = definition(&idx, &dir, "a.py", Position { line: 3, character: 0 });
        assert!(links.is_empty());
    }

    #[test]
    fn definition_import_unknown_target_skips() {
        let dir = temp_dir("importunknown");
        let mut graph = serde_json::json!({
            "version": 1,
            "sources": [{"path":"a.py","lang":"PY","sha256":"aaa","bytes":10,"lines":1}],
            "symbols": [],
            "edges": [],
            "imports": [{"file":"a.py","line":1,"module":"b","name":"thing","alias":"thing","star":false,"target":"nope.py","tag":"EXTRACTED"}],
            "unresolved": []
        });
        fs::write(dir.join("a.py"), "from b import thing\n").unwrap();
        let idx = Index::from_json_str(&serde_json::to_string(&graph).unwrap(), &dir).unwrap();
        let links = definition(&idx, &dir, "a.py", Position { line: 0, character: 0 });
        assert!(links.is_empty());
    }

    #[test]
    fn definition_ambiguous_call_site_multiple() {
        let dir = temp_dir("ambiguous");
        fs::write(dir.join("a.py"), "def foo():\n    bar()\n").unwrap();
        fs::write(dir.join("b.py"), "def x():\n    pass\n").unwrap();
        fs::write(dir.join("c.py"), "def y():\n    pass\n").unwrap();
        let graph = serde_json::json!({
            "version": 1,
            "sources": [
                {"path":"a.py","lang":"PY","sha256":"a","bytes":1,"lines":2},
                {"path":"b.py","lang":"PY","sha256":"b","bytes":1,"lines":2},
                {"path":"c.py","lang":"PY","sha256":"c","bytes":1,"lines":2}
            ],
            "symbols": [
                {"id":"a.py:foo","name":"foo","owner":"","file":"a.py","line":1,"end_line":2,"kind":"function","lang":"PY","params":[]},
                {"id":"b.py:x","name":"x","owner":"","file":"b.py","line":1,"end_line":2,"kind":"function","lang":"PY","params":[]},
                {"id":"c.py:y","name":"y","owner":"","file":"c.py","line":1,"end_line":2,"kind":"function","lang":"PY","params":[]}
            ],
            "edges": [
                {"caller":"a.py:foo","callee":"b.py:x","line":2,"kind":"call","tag":"EXTRACTED","strategy":"s"},
                {"caller":"a.py:foo","callee":"c.py:y","line":2,"kind":"call","tag":"EXTRACTED","strategy":"s"}
            ],
            "imports": [],
            "unresolved": []
        });
        let idx = Index::from_json_str(&serde_json::to_string(&graph).unwrap(), &dir).unwrap();
        let links = definition(&idx, &dir, "a.py", Position { line: 1, character: 4 });
        assert_eq!(links.len(), 2);
    }
}
