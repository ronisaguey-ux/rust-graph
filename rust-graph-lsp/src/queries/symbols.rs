use std::collections::HashSet;
use std::path::Path;

use lsp_types::{DocumentSymbol, Location, Position, Range, SymbolInformation, SymbolKind};

use crate::index::Index;
use crate::position::LineIndex;
use crate::util::rel_to_uri;

pub fn symbol_kind(kind: &str) -> SymbolKind {
    match kind.to_lowercase().as_str() {
        "function" | "macro" => SymbolKind::FUNCTION,
        "method" => SymbolKind::METHOD,
        "class" => SymbolKind::CLASS,
        "struct" => SymbolKind::STRUCT,
        "interface" | "trait" => SymbolKind::INTERFACE,
        "module" | "namespace" => SymbolKind::MODULE,
        "enum" => SymbolKind::ENUM,
        "enummember" => SymbolKind::ENUM_MEMBER,
        "field" => SymbolKind::FIELD,
        "property" => SymbolKind::PROPERTY,
        "constant" => SymbolKind::CONSTANT,
        "variable" => SymbolKind::VARIABLE,
        "constructor" => SymbolKind::CONSTRUCTOR,
        "type" | "typeparam" => SymbolKind::TYPE_PARAMETER,
        "operator" => SymbolKind::OPERATOR,
        "key" => SymbolKind::KEY,
        _ => SymbolKind::FUNCTION,
    }
}

pub fn document_symbols(index: &Index, root: &Path, file: &str) -> Vec<DocumentSymbol> {
    let _ = root;
    let mut out = Vec::new();
    for sym in index.symbols_in_file(file) {
        let range = match index.files_by_path.get(file) {
            Some(fi) => fi.lines.range_for_lines(sym.line, sym.end_line),
            None => LineIndex::default().range_for_lines(1, 1),
        };
        let pos = Position {
            line: sym.line.saturating_sub(1),
            character: 0,
        };
        let selection_range = Range {
            start: pos,
            end: pos,
        };
        let name = index.s(sym.name).to_string();
        let owner = index.s(sym.owner);
        let detail = if owner.is_empty() {
            None
        } else {
            Some(format!("{}.{}", owner, name))
        };
        out.push(DocumentSymbol {
            name,
            detail,
            kind: symbol_kind(index.sym_kind(sym.kind)),
            tags: None,
            deprecated: None,
            range,
            selection_range,
            children: None,
        });
    }
    out
}

pub fn workspace_symbols(
    index: &Index,
    root: &Path,
    query: &str,
    limit: usize,
) -> Vec<SymbolInformation> {
    let limit = if limit == 0 { 100 } else { limit };
    let mut out = Vec::new();

    if query.is_empty() {
        let mut idxs: Vec<u32> = (0..index.symbols.len() as u32).collect();
        idxs.sort_by(|&a, &b| index.s(index.symbols[a as usize].id).cmp(index.s(index.symbols[b as usize].id)));
        let mut seen = HashSet::new();
        for idx in idxs {
            let sym = &index.symbols[idx as usize];
            if !seen.insert(sym.id) {
                continue;
            }
            if let Some(info) = build_info(index, root, sym) {
                out.push(info);
                if out.len() >= limit {
                    break;
                }
            }
        }
        return out;
    }

    let q = query.to_lowercase();
    let limit = if limit == 0 { 100 } else { limit };
    let cap = limit * 2;
    let mut buckets: [std::collections::BinaryHeap<(usize, &str, u32)>; 4] = Default::default();
    let q_ascii = q.is_ascii();
    for (key, sym_idxs) in index.name_entries() {
        let lowered;
        let hay: &str = if q_ascii {
            key
        } else {
            lowered = key.to_lowercase();
            lowered.as_str()
        };
        let rank = if q.is_empty() || hay.eq_ignore_ascii_case(&q) {
            0
        } else if starts_with_ci(hay, &q) {
            1
        } else if contains_ci(hay, &q) {
            2
        } else if is_subsequence_ci(hay, &q) {
            3
        } else {
            continue;
        };
        let name_len = key.len();
        for &sym_idx in sym_idxs {
            let sym_id_str = index.s(index.symbols[sym_idx as usize].id);
            let item = (name_len, sym_id_str, sym_idx);
            let heap = &mut buckets[rank];
            if heap.len() < cap {
                heap.push(item);
            } else if let Some(worst) = heap.peek() {
                if item < *worst {
                    heap.pop();
                    heap.push(item);
                }
            }
        }
    }

    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for heap in buckets.into_iter() {
        let mut items: Vec<(usize, &str, u32)> = heap.into_vec();
        items.sort();
        for (_, _, sym_idx) in items {
            if out.len() >= limit {
                break;
            }
            let sym = &index.symbols[sym_idx as usize];
            if !seen.insert(sym.id) {
                continue;
            }
            if let Some(info) = build_info(index, root, sym) {
                out.push(info);
            }
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn starts_with_ci(hay: &str, needle: &str) -> bool {
    hay.len() >= needle.len()
        && hay.as_bytes()[..needle.len()].eq_ignore_ascii_case(needle.as_bytes())
}

fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    hay.as_bytes()
        .windows(needle.len())
        .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
}

fn is_subsequence_ci(hay: &str, needle: &str) -> bool {
    let mut it = hay.chars();
    for c in needle.chars() {
        if !it.any(|x| x.eq_ignore_ascii_case(&c)) {
            return false;
        }
    }
    true
}

fn build_info(index: &Index, root: &Path, sym: &crate::index::CompactSymbol) -> Option<SymbolInformation> {
    let sym_file = index.s(sym.file);
    let uri = rel_to_uri(root, sym_file)?;
    let range = match index.files_by_path.get(sym_file) {
        Some(fi) => fi.lines.range_for_lines(sym.line, sym.end_line),
        None => LineIndex::default().range_for_lines(1, 1),
    };
    let owner = index.s(sym.owner);
    let container_name = if owner.is_empty() {
        None
    } else {
        Some(owner.to_string())
    };
    Some(SymbolInformation {
        name: index.s(sym.name).to_string(),
        kind: symbol_kind(index.sym_kind(sym.kind)),
        tags: None,
        deprecated: None,
        location: Location { uri, range },
        container_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn symbol_kind_mapping() {
        assert_eq!(symbol_kind("Function"), SymbolKind::FUNCTION);
        assert_eq!(symbol_kind("method"), SymbolKind::METHOD);
        assert_eq!(symbol_kind("TRAIT"), SymbolKind::INTERFACE);
        assert_eq!(symbol_kind("typeparam"), SymbolKind::TYPE_PARAMETER);
        assert_eq!(symbol_kind("unknown"), SymbolKind::FUNCTION);
    }

    #[test]
    fn document_symbols_basic() {
        let dir = std::env::temp_dir().join("rg-symbols-doc");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = "a.rs";
        fs::write(dir.join(file), "fn foo() {}\n").unwrap();
        let json = format!(
            r#"{{"sources":[{{"path":"{file}","lang":"RUST","sha256":"x","bytes":1,"lines":1}}],"symbols":[{{"id":"{file}:foo","name":"foo","owner":"","file":"{file}","line":1,"end_line":1,"kind":"function","lang":"RUST","params":[]}}],"edges":[],"imports":[],"unresolved":[]}}"#
        );
        let idx = Index::from_json_str(&json, &dir).unwrap();
        let syms = document_symbols(&idx, &dir, file);
        assert_eq!(syms.len(), 1);
        assert_eq!(syms[0].name, "foo");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn workspace_symbols_empty_and_fuzzy() {
        let dir = std::env::temp_dir().join("rg-symbols-ws");
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let file = "a.rs";
        fs::write(dir.join(file), "fn foo() {}\nfn foobar() {}\n").unwrap();
        let json = format!(
            r#"{{"sources":[{{"path":"{file}","lang":"RUST","sha256":"x","bytes":1,"lines":2}}],"symbols":[{{"id":"{file}:foo","name":"foo","owner":"","file":"{file}","line":1,"end_line":1,"kind":"function","lang":"RUST","params":[]}},{{"id":"{file}:foobar","name":"foobar","owner":"","file":"{file}","line":2,"end_line":2,"kind":"function","lang":"RUST","params":[]}}],"edges":[],"imports":[],"unresolved":[]}}"#
        );
        let idx = Index::from_json_str(&json, &dir).unwrap();
        let all = workspace_symbols(&idx, &dir, "", 0);
        assert_eq!(all.len(), 2);
        let sub = workspace_symbols(&idx, &dir, "fbr", 0);
        assert_eq!(sub.len(), 1);
        assert_eq!(sub[0].name, "foobar");
        let _ = fs::remove_dir_all(&dir);
    }
}
