use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use lsp_types::{
    CallHierarchyIncomingCall, CallHierarchyItem, CallHierarchyOutgoingCall, Position, Range,
};
use serde_json::json;

use crate::index::{Index, Symbol};
use crate::position::LineIndex;
use crate::queries::symbols::symbol_kind;
use crate::util::{rel_from_uri, rel_to_uri};

pub fn item_for_symbol(index: &Index, root: &Path, symbol: &Symbol) -> Option<CallHierarchyItem> {
    item_with_tag(index, root, symbol, "EXTRACTED")
}

pub fn item_with_tag(
    index: &Index,
    root: &Path,
    symbol: &Symbol,
    tag: &str,
) -> Option<CallHierarchyItem> {
    let uri = rel_to_uri(root, &symbol.file)?;
    let range = match index.files_by_path.get(&symbol.file) {
        Some(fi) => fi.lines.range_for_lines(symbol.line, symbol.end_line),
        None => LineIndex::default().range_for_lines(1, 1),
    };
    let pos = Position {
        line: symbol.line.saturating_sub(1),
        character: 0,
    };
    let selection_range = Range {
        start: pos,
        end: pos,
    };
    let detail = Some(if symbol.owner.is_empty() {
        symbol.params.join(", ")
    } else {
        format!("{}.{}", symbol.owner, symbol.name)
    });
    Some(CallHierarchyItem {
        name: symbol.name.clone(),
        kind: symbol_kind(&symbol.kind),
        tags: None,
        detail,
        uri,
        range,
        selection_range,
        data: Some(json!({"symbol_id": symbol.id, "tag": tag})),
    })
}

pub fn symbol_id_from_item(index: &Index, item: &CallHierarchyItem) -> Option<String> {
    if let Some(data) = &item.data {
        if let Some(obj) = data.as_object() {
            if let Some(v) = obj.get("symbol_id") {
                if let Some(s) = v.as_str() {
                    return Some(s.to_string());
                }
            }
        }
    }
    let file = rel_from_uri(&item.uri, &index.root)?;
    let target_line = item.selection_range.start.line + 1;
    for sym in index.symbols_in_file(&file) {
        if sym.name == item.name && sym.line == target_line {
            return Some(sym.id.clone());
        }
    }
    None
}

pub fn prepare(index: &Index, root: &Path, file: &str, position: Position) -> Vec<CallHierarchyItem> {
    // (a) symbol at cursor
    if let Some(sym) = index.symbol_at(file, position) {
        if let Some(item) = item_for_symbol(index, root, sym) {
            return vec![item];
        }
        return Vec::new();
    }

    let line1 = position.line + 1;

    // (b) import line -> target file + name symbol
    if let Some(imports) = index.imports_by_file.get(file) {
        for imp in imports {
            if imp.line != line1 {
                continue;
            }
            let mut target_file = imp.target.clone();
            if target_file.is_none() {
                for path in index.files_by_path.keys() {
                    if path == &imp.module || path.ends_with(&imp.module) || imp.module.ends_with(path) {
                        target_file = Some(path.clone());
                        break;
                    }
                }
            }
            if let Some(tf) = target_file {
                if index.symbols_by_file.contains_key(&tf) {
                    let mut wanted: Vec<&str> = Vec::new();
                    if !imp.name.is_empty() {
                        wanted.push(imp.name.as_str());
                    }
                    if !imp.alias.is_empty() {
                        wanted.push(imp.alias.as_str());
                    }
                    let mut seen = HashSet::new();
                    let mut items = Vec::new();
                    for id in index.symbols_by_file.get(&tf).cloned().unwrap_or_default() {
                        if let Some(sym) = index.symbols_by_id.get(&id) {
                            if wanted.is_empty() || wanted.iter().any(|w| *w == sym.name) {
                                if seen.insert(sym.id.clone()) {
                                    if let Some(item) = item_for_symbol(index, root, sym) {
                                        items.push(item);
                                    }
                                }
                            }
                        }
                    }
                    if !items.is_empty() {
                        return items;
                    }
                }
            }
        }
    }

    // (c) call site -> enclosing symbol edges by caller line/kind call
    if let Some(enc) = index.enclosing_symbol(file, line1) {
        let mut seen_callee: HashSet<String> = HashSet::new();
        let mut items = Vec::new();
        if let Some(edges) = index.edges_by_caller.get(&enc.id) {
            for edge in edges {
                if edge.kind != "call" {
                    continue;
                }
                if edge.line != line1 {
                    continue;
                }
                if !seen_callee.insert(edge.callee.clone()) {
                    continue;
                }
                if let Some(callee_sym) = index.symbol(&edge.callee) {
                    if let Some(item) = item_with_tag(index, root, callee_sym, &edge.tag) {
                        items.push(item);
                    }
                }
            }
        }
        return items;
    }

    Vec::new()
}

pub fn incoming(
    index: &Index,
    root: &Path,
    item: &CallHierarchyItem,
) -> Vec<CallHierarchyIncomingCall> {
    let mut out = Vec::new();
    let Some(id) = symbol_id_from_item(index, item) else {
        return out;
    };

    let mut groups: BTreeMap<String, (Vec<u32>, String)> = BTreeMap::new();
    if let Some(edges) = index.edges_by_callee.get(&id) {
        for edge in edges {
            if edge.kind != "call" {
                continue;
            }
            let entry = groups
                .entry(edge.caller.clone())
                .or_insert_with(|| (Vec::new(), edge.tag.clone()));
            entry.0.push(edge.line);
        }
    }

    for (caller_id, (mut lines, tag)) in groups {
        let Some(caller_sym) = index.symbol(&caller_id) else {
            continue;
        };
        let Some(from) = item_with_tag(index, root, caller_sym, &tag) else {
            continue;
        };
        lines.sort();
        let from_ranges: Vec<Range> = lines
            .into_iter()
            .map(|l| {
                let pos = Position {
                    line: l.saturating_sub(1),
                    character: 0,
                };
                Range {
                    start: pos,
                    end: pos,
                }
            })
            .collect();
        out.push(CallHierarchyIncomingCall { from, from_ranges });
    }
    out
}

pub fn outgoing(
    index: &Index,
    root: &Path,
    item: &CallHierarchyItem,
) -> Vec<CallHierarchyOutgoingCall> {
    let mut out = Vec::new();
    let Some(id) = symbol_id_from_item(index, item) else {
        return out;
    };

    let mut groups: BTreeMap<String, (Vec<u32>, String)> = BTreeMap::new();
    if let Some(edges) = index.edges_by_caller.get(&id) {
        for edge in edges {
            if edge.kind != "call" {
                continue;
            }
            let entry = groups
                .entry(edge.callee.clone())
                .or_insert_with(|| (Vec::new(), edge.tag.clone()));
            entry.0.push(edge.line);
        }
    }

    for (callee_id, (mut lines, tag)) in groups {
        let Some(callee_sym) = index.symbol(&callee_id) else {
            continue;
        };
        let Some(to) = item_with_tag(index, root, callee_sym, &tag) else {
            continue;
        };
        lines.sort();
        let from_ranges: Vec<Range> = lines
            .into_iter()
            .map(|l| {
                let pos = Position {
                    line: l.saturating_sub(1),
                    character: 0,
                };
                Range {
                    start: pos,
                    end: pos,
                }
            })
            .collect();
        out.push(CallHierarchyOutgoingCall { to, from_ranges });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn item_for_symbol_basic() {
        let dir = std::env::temp_dir().join("rg-ch-item");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = "a.rs";
        fs::write(dir.join(file), "fn foo() {}\n").unwrap();
        let json = format!(
            r#"{{"sources":[{{"path":"{file}","lang":"RUST","sha256":"x","bytes":1,"lines":1}}],"symbols":[{{"id":"{file}:foo","name":"foo","owner":"","file":"{file}","line":1,"end_line":1,"kind":"function","lang":"RUST","params":[]}}],"edges":[],"imports":[],"unresolved":[]}}"#
        );
        let idx = Index::from_json_str(&json, &dir).unwrap();
        let sym = idx.symbol(&format!("{file}:foo")).unwrap().clone();
        let item = item_for_symbol(&idx, &dir, &sym).unwrap();
        assert_eq!(item.name, "foo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn outgoing_groups() {
        let dir = std::env::temp_dir().join("rg-ch-out");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = "a.rs";
        fs::write(dir.join(file), "fn foo() {}\nfn bar() {}\n").unwrap();
        let json = format!(
            r#"{{"sources":[{{"path":"{file}","lang":"RUST","sha256":"x","bytes":1,"lines":2}}],"symbols":[{{"id":"{file}:foo","name":"foo","owner":"","file":"{file}","line":1,"end_line":1,"kind":"function","lang":"RUST","params":[]}},{{"id":"{file}:bar","name":"bar","owner":"","file":"{file}","line":2,"end_line":2,"kind":"function","lang":"RUST","params":[]}}],"edges":[{{"caller":"{file}:foo","callee":"{file}:bar","line":1,"kind":"call","tag":"EXTRACTED","strategy":"s"}}],"imports":[],"unresolved":[]}}"#
        );
        let idx = Index::from_json_str(&json, &dir).unwrap();
        let sym = idx.symbol(&format!("{file}:foo")).unwrap().clone();
        let item = item_for_symbol(&idx, &dir, &sym).unwrap();
        let calls = outgoing(&idx, &dir, &item);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].to.name, "bar");
        let _ = fs::remove_dir_all(&dir);
    }
}
