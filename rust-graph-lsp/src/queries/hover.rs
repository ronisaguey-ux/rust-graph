use std::path::Path;

use lsp_types::{Hover, HoverContents, MarkupContent, MarkupKind, Position, Range};

use crate::index::{Index, Symbol};

pub fn hover(index: &Index, root: &Path, file: &str, position: Position) -> Option<Hover> {
    let (symbol, inferred) = resolve(index, file, position)?;
    let source = std::fs::read_to_string(root.join(&symbol.file)).unwrap_or_default();
    let lines: Vec<&str> = source.lines().collect();

    let signature = build_signature(symbol, &lines);
    let doc = collect_doc(symbol, &lines);

    let mut value = format!("```\n{signature}\n```");
    if !doc.is_empty() {
        value.push_str("\n---\n");
        value.push_str(&doc);
    }
    if inferred {
        value.push_str("\n*(inferred edge \u{2014} not a resolved definition)*");
    }

    let line0 = symbol.line.saturating_sub(1);
    let end_char = index
        .files_by_path
        .get(&symbol.file)
        .and_then(|fi| fi.lines.line_length_utf16(line0))
        .unwrap_or(0);
    let range = Range {
        start: Position { line: line0, character: 0 },
        end: Position { line: line0, character: end_char },
    };

    Some(Hover {
        contents: HoverContents::Markup(MarkupContent {
            kind: MarkupKind::Markdown,
            value,
        }),
        range: Some(range),
    })
}

fn resolve<'a>(index: &'a Index, file: &str, position: Position) -> Option<(&'a Symbol, bool)> {
    // 1. Direct symbol at cursor.
    if let Some(sym) = index.symbol_at(file, position) {
        return Some((sym, false));
    }

    let line1 = position.line + 1;

    // 2. Import line.
    if let Some(imports) = index.imports_by_file.get(file) {
        for imp in imports {
            if imp.line != line1 {
                continue;
            }
            let tf = match imp.target.as_deref() {
                Some(tf) if index.files_by_path.contains_key(tf) => tf,
                _ => continue,
            };
            if imp.name.is_empty() {
                return None;
            }
            let mut cands: Vec<&Symbol> = index
                .symbols_by_file
                .get(tf)
                .into_iter()
                .flat_map(|ids| ids.iter())
                .filter_map(|id| index.symbols_by_id.get(id))
                .filter(|s| s.name == imp.name)
                .collect();
            cands.sort_by(|a, b| {
                let oa = !a.owner.is_empty();
                let ob = !b.owner.is_empty();
                oa.cmp(&ob)
                    .then_with(|| a.line.cmp(&b.line))
                    .then_with(|| a.id.cmp(&b.id))
            });
            return cands.first().map(|s| (*s, false));
        }
    }

    // 3. Call site.
    let caller = index.enclosing_symbol(file, line1)?;
    let mut matched: Option<(&'a Symbol, bool)> = None;
    if let Some(edges) = index.edges_by_caller.get(&caller.id) {
        for edge in edges {
            if edge.line == line1 && edge.kind == "call" {
                if let Some(callee) = index.symbols_by_id.get(&edge.callee) {
                    matched = Some((callee, edge.tag == "INFERRED"));
                    break;
                }
            }
        }
    }
    if matched.is_some() {
        return matched;
    }
    // If there is an unresolved candidate for this caller and line, do not guess.
    let has_unresolved = index.unresolved_by_name.values().any(|cands| {
        cands
            .iter()
            .any(|c| c.caller == caller.id && c.line == line1)
    });
    if has_unresolved {
        return None;
    }
    None
}

fn build_signature(symbol: &Symbol, lines: &[&str]) -> String {
    let mut sig = "";
    if symbol.line >= 1 {
        if let Some(raw) = lines.get((symbol.line - 1) as usize) {
            sig = raw.trim();
        }
    }
    let trimmed = sig.trim_end_matches(|c| matches!(c, '{' | ':' | ';')).trim();
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if !symbol.params.is_empty() {
        return format!("{}({})", symbol.name, symbol.params.join(", "));
    }
    symbol.name.clone()
}

fn strip_comment_marker(line: &str) -> Option<&str> {
    let trimmed = line.trim();
    for marker in ["///", "//", "/*", "--", "*", "#", ";"] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some(rest.strip_prefix(' ').unwrap_or(rest));
        }
    }
    None
}

fn collect_doc(symbol: &Symbol, lines: &[&str]) -> String {
    let mut collected: Vec<&str> = Vec::new();
    if symbol.line < 2 {
        return String::new();
    }
    let mut idx = (symbol.line - 2) as isize;
    while idx >= 0 && collected.len() < 40 {
        let line = lines.get(idx as usize).copied().unwrap_or("");
        match strip_comment_marker(line) {
            Some(content) => {
                collected.push(content);
                idx -= 1;
            }
            None => break,
        }
    }
    collected.reverse();
    collected.join("\n").trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rg-hover-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn pos(line: u32) -> Position {
        Position { line, character: 0 }
    }

    #[test]
    fn hover_on_definition_signature_doc_range() {
        let root = tmpdir("def");
        fs::write(
            root.join("a.rs"),
            "// Add two numbers\n/// more detail\npub fn add(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
        )
        .unwrap();
        let json = r#"{"sources":[{"path":"a.rs","lang":"rust","sha256":"x"}],"symbols":[{"id":"s1","name":"add","owner":"","file":"a.rs","line":3,"end_line":5,"kind":"function","lang":"rust","params":["a: i32","b: i32"]}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let h = hover(&idx, &root, "a.rs", pos(2)).unwrap();
        let value = match h.contents {
            HoverContents::Markup(m) => m.value,
            _ => panic!("expected markup"),
        };
        assert!(value.contains("pub fn add(a: i32, b: i32) -> i32"), "{value}");
        assert!(value.contains("Add two numbers"), "{value}");
        assert!(value.contains("more detail"), "{value}");
        let range = h.range.unwrap();
        assert_eq!(range.start.line, 2);
        assert_eq!(range.start.character, 0);
        assert_eq!(range.end.line, 2);
        assert_eq!(range.end.character, 35);
    }

    #[test]
    fn hover_on_call_site_returns_target() {
        let root = tmpdir("call");
        fs::write(
            root.join("a.rs"),
            "fn caller() {\n    callee();\n}\n",
        )
        .unwrap();
        fs::write(root.join("b.rs"), "fn callee() {}\n").unwrap();
        let json = r#"{"sources":[{"path":"a.rs","lang":"rust","sha256":"x"},{"path":"b.rs","lang":"rust","sha256":"y"}],"symbols":[{"id":"c","name":"caller","owner":"","file":"a.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":[]},{"id":"t","name":"callee","owner":"","file":"b.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]}],"edges":[{"caller":"c","callee":"t","line":2,"kind":"call","tag":"EXTRACTED","strategy":"name"}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let h = hover(&idx, &root, "a.rs", pos(1)).unwrap();
        let value = match h.contents {
            HoverContents::Markup(m) => m.value,
            _ => panic!("expected markup"),
        };
        assert!(value.contains("fn callee()"), "{value}");
        assert!(!value.contains("inferred"), "{value}");
    }

    #[test]
    fn hover_inferred_call_site_note() {
        let root = tmpdir("inf");
        fs::write(root.join("a.rs"), "fn caller() {\n    callee();\n}\n").unwrap();
        fs::write(root.join("b.rs"), "fn callee() {}\n").unwrap();
        let json = r#"{"sources":[{"path":"a.rs","lang":"rust","sha256":"x"},{"path":"b.rs","lang":"rust","sha256":"y"}],"symbols":[{"id":"c","name":"caller","owner":"","file":"a.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":[]},{"id":"t","name":"callee","owner":"","file":"b.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]}],"edges":[{"caller":"c","callee":"t","line":2,"kind":"call","tag":"INFERRED","strategy":"heuristic"}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let h = hover(&idx, &root, "a.rs", pos(1)).unwrap();
        let value = match h.contents {
            HoverContents::Markup(m) => m.value,
            _ => panic!("expected markup"),
        };
        assert!(value.contains("fn callee()"), "{value}");
        assert!(value.contains("inferred edge"), "{value}");
    }

    #[test]
    fn hover_on_import_line_resolves() {
        let root = tmpdir("imp");
        fs::write(root.join("a.rs"), "use b::Thing;\nfn f() {}\n").unwrap();
        fs::write(root.join("b.rs"), "pub struct Thing;\n").unwrap();
        let json = r#"{"sources":[{"path":"a.rs","lang":"rust","sha256":"x"},{"path":"b.rs","lang":"rust","sha256":"y"}],"symbols":[{"id":"t","name":"Thing","owner":"","file":"b.rs","line":1,"end_line":1,"kind":"struct","lang":"rust","params":[]}],"imports":[{"file":"a.rs","line":1,"module":"b","name":"Thing","alias":"","star":false,"target":"b.rs","tag":"EXTRACTED"}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let h = hover(&idx, &root, "a.rs", pos(0)).unwrap();
        let value = match h.contents {
            HoverContents::Markup(m) => m.value,
            _ => panic!("expected markup"),
        };
        assert!(value.contains("pub struct Thing"), "{value}");
    }

    #[test]
    fn hover_unresolved_position_returns_none() {
        let root = tmpdir("none");
        fs::write(root.join("a.rs"), "fn caller() {\n    unknown();\n}\n").unwrap();
        let json = r#"{"sources":[{"path":"a.rs","lang":"rust","sha256":"x"}],"symbols":[{"id":"c","name":"caller","owner":"","file":"a.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":[]}],"unresolved":[{"caller":"c","name":"unknown","line":2,"reason":"notfound"}]}"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        assert!(hover(&idx, &root, "a.rs", pos(1)).is_none());
        assert!(hover(&idx, &root, "a.rs", pos(2)).is_none());
    }
}
