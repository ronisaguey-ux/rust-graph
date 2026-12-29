use std::collections::HashSet;
use std::path::Path;

use lsp_types::{CompletionItem, CompletionItemKind, Documentation, Position};

use crate::index::{CompactSymbol, Index};
use crate::position::LineIndex;

fn read_source(root: &Path, file: &str) -> String {
    std::fs::read_to_string(root.join(file)).unwrap_or_default()
}

pub fn map_kind(kind: &str) -> CompletionItemKind {
    match kind.to_ascii_lowercase().as_str() {
        "function" | "macro" => CompletionItemKind::FUNCTION,
        "method" => CompletionItemKind::METHOD,
        "class" => CompletionItemKind::CLASS,
        "struct" => CompletionItemKind::STRUCT,
        "interface" | "trait" => CompletionItemKind::INTERFACE,
        "module" | "namespace" => CompletionItemKind::MODULE,
        "enum" => CompletionItemKind::ENUM,
        "field" => CompletionItemKind::FIELD,
        "property" => CompletionItemKind::PROPERTY,
        "constant" | "const" => CompletionItemKind::CONSTANT,
        "variable" | "var" => CompletionItemKind::VARIABLE,
        "constructor" => CompletionItemKind::CONSTRUCTOR,
        "type" | "type_parameter" | "typeparameter" => CompletionItemKind::TYPE_PARAMETER,
        _ => CompletionItemKind::VARIABLE,
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn leading_ident(s: &str) -> Option<String> {
    let t = s.trim_start();
    let mut chars = t.chars();
    let first = chars.next()?;
    if !is_ident_start(first) {
        // allow leading `&`, `*`, `...` to reach an identifier conservatively
        if first == '&' || first == '*' {
            return leading_ident(chars.as_str());
        }
        return None;
    }
    let mut out = String::new();
    out.push(first);
    for c in chars {
        if is_ident_char(c) {
            out.push(c);
        } else {
            break;
        }
    }
    Some(out)
}

fn ident_tokens(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for c in s.chars() {
        if is_ident_char(c) {
            cur.push(c);
        } else if !cur.is_empty() {
            if cur.chars().next().map(is_ident_start).unwrap_or(false) {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if !cur.is_empty() && cur.chars().next().map(is_ident_start).unwrap_or(false) {
        out.push(cur);
    }
    out
}

fn last_ident(s: &str) -> Option<String> {
    ident_tokens(s).pop()
}

fn type_ident_from_annotation(s: &str) -> Option<String> {
    // Strip qualifiers: take the last dotted segment, then leading identifier
    // (drops `&`, `*`, generics/arrays).
    let t = s.trim();
    let seg = t.rsplit('.').next().unwrap_or(t).trim();
    let mut seg = seg;
    loop {
        let next = seg.trim_start_matches(|c: char| matches!(c, '&' | '*' | '?' | ' ' | '\t'));
        if next == seg {
            break;
        }
        seg = next;
    }
    leading_ident(seg)
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "let"
            | "var"
            | "const"
            | "val"
            | "final"
            | "mut"
            | "ref"
            | "return"
            | "if"
            | "else"
            | "elif"
            | "while"
            | "for"
            | "in"
            | "def"
            | "fn"
            | "function"
            | "class"
            | "struct"
            | "enum"
            | "trait"
            | "impl"
            | "use"
            | "mod"
            | "pub"
            | "match"
            | "case"
            | "switch"
            | "break"
            | "continue"
            | "import"
            | "from"
            | "as"
            | "async"
            | "await"
            | "yield"
            | "throw"
            | "new"
            | "this"
            | "self"
            | "true"
            | "false"
            | "null"
            | "none"
            | "None"
            | "True"
            | "False"
            | "undefined"
            | "default"
            | "type"
            | "interface"
            | "namespace"
            | "package"
            | "func"
            | "go"
            | "defer"
            | "select"
            | "range"
            | "loop"
            | "where"
            | "with"
            | "try"
            | "except"
            | "finally"
            | "raise"
            | "pass"
            | "del"
            | "assert"
            | "global"
            | "nonlocal"
            | "lambda"
            | "not"
            | "and"
            | "or"
            | "is"
    )
}

fn param_name(param: &str) -> Option<String> {
    let head = param
        .split([':', '='])
        .next()
        .unwrap_or(param)
        .trim();
    for tok in head.split_whitespace() {
        if let Some(id) = leading_ident(tok) {
            if !is_keyword(&id) {
                return Some(id);
            }
        }
    }
    None
}

fn parse_param_annotation(param: &str) -> Option<(String, String)> {
    let p = param.trim();
    if p.is_empty() {
        return None;
    }
    if let Some((left, right)) = p.split_once(':') {
        let name = {
            let mut found = None;
            for tok in left.split_whitespace() {
                if let Some(id) = leading_ident(tok) {
                    if !is_keyword(&id) {
                        found = Some(id);
                        break;
                    }
                }
            }
            found?
        };
        let ty_part = right.split('=').next().unwrap_or(right);
        let ty = last_ident(ty_part)?;
        return Some((name, ty));
    }
    // "Type name" form
    let before_default = p.split('=').next().unwrap_or(p).trim();
    let toks: Vec<&str> = before_default.split_whitespace().collect();
    if toks.len() >= 2 {
        let name = last_ident(toks[toks.len() - 1])?;
        let ty = last_ident(toks[toks.len() - 2])?;
        return Some((name, ty));
    }
    None
}

fn local_decl_name(line: &str) -> Option<String> {
    let t = line.trim();
    if t.is_empty()
        || t.starts_with("//")
        || t.starts_with('#')
        || t.starts_with("/*")
        || t.starts_with('*')
    {
        return None;
    }
    for kw in ["let ", "var ", "const ", "val ", "final "] {
        if let Some(rest) = t.strip_prefix(kw) {
            let mut rest = rest.trim_start();
            for m in ["mut ", "ref "] {
                if let Some(r) = rest.strip_prefix(m) {
                    rest = r.trim_start();
                    break;
                }
            }
            if let Some(id) = leading_ident(rest) {
                if !is_keyword(&id) {
                    return Some(id);
                }
            }
            return None;
        }
    }
    let id = leading_ident(t)?;
    if is_keyword(&id) {
        return None;
    }
    let rest = t[id.len()..].trim_start();
    if rest.starts_with("::") {
        return None;
    }
    if rest.starts_with(':') {
        return Some(id);
    }
    if let Some(r) = rest.strip_prefix('=') {
        if r.starts_with('=') || r.starts_with('>') || r.starts_with('~') {
            return None;
        }
        return Some(id);
    }
    None
}

fn receiver_declared_type(line: &str, receiver: &str) -> Option<String> {
    let mut t = line.trim();
    if t.is_empty()
        || t.starts_with("//")
        || t.starts_with('#')
        || t.starts_with("/*")
        || t.starts_with('*')
    {
        return None;
    }
    loop {
        let mut stripped = false;
        for kw in ["let ", "var ", "const ", "val ", "final "] {
            if let Some(rest) = t.strip_prefix(kw) {
                t = rest.trim_start();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    for m in ["mut ", "ref "] {
        if let Some(rest) = t.strip_prefix(m) {
            t = rest.trim_start();
            break;
        }
    }
    let name = leading_ident(t)?;
    if name != receiver {
        return None;
    }
    let after = t[name.len()..].trim_start();
    if let Some(rest) = after.strip_prefix(':') {
        if rest.starts_with(':') {
            return None;
        }
        let ty_part = rest
            .split(['=', ',', ';', '{'])
            .next()
            .unwrap_or(rest)
            .trim();
        return type_ident_from_annotation(ty_part);
    }
    if let Some(rest) = after.strip_prefix('=') {
        if rest.starts_with('=') || rest.starts_with('>') || rest.starts_with('~') {
            return None;
        }
        let mut rhs = rest.trim_start();
        if let Some(r) = rhs.strip_prefix("new ") {
            rhs = r.trim_start();
        }
        let ty = leading_ident(rhs)?;
        if is_keyword(&ty) {
            return None;
        }
        let tail = rhs[ty.len()..].trim_start();
        let tail = if tail.starts_with('<') {
            match tail.find('>') {
                Some(pos) => tail[pos + 1..].trim_start(),
                None => tail,
            }
        } else {
            tail
        };
        if tail.starts_with('(') || tail.starts_with('{') {
            return Some(ty);
        }
        return None;
    }
    None
}

enum CursorMode {
    Scope,
    Member(String),
    Complex,
}

fn detect_cursor_mode(prefix: &str) -> CursorMode {
    let t = prefix.trim_end();
    if !t.ends_with('.') {
        return CursorMode::Scope;
    }
    let before_dot = &t[..t.len() - 1];
    if before_dot.ends_with('.') {
        // range operator '..' / '...' or field after spread: not a member access
        return CursorMode::Scope;
    }
    let b = before_dot.trim_end();
    match b.chars().last() {
        Some(')') | Some(']') => CursorMode::Complex,
        Some(c) if is_ident_char(c) => {
            let rev: String = b
                .chars()
                .rev()
                .take_while(|&c| is_ident_char(c))
                .collect();
            let recv: String = rev.chars().rev().collect();
            if recv.is_empty() {
                CursorMode::Complex
            } else {
                CursorMode::Member(recv)
            }
        }
        _ => CursorMode::Complex,
    }
}

fn push_item(
    items: &mut Vec<CompletionItem>,
    seen: &mut HashSet<String>,
    label: String,
    kind: CompletionItemKind,
    detail: Option<String>,
    sort_text: Option<String>,
) {
    if label.is_empty() || !seen.insert(label.clone()) {
        return;
    }
    let mut item = CompletionItem::default();
    item.label = label;
    item.kind = Some(kind);
    item.detail = detail;
    item.sort_text = sort_text;
    items.push(item);
}

fn id_owner(id: &str) -> Option<&str> {
    let tail = id.rsplit(':').next()?;
    let (owner, _name) = tail.rsplit_once('.')?;
    Some(owner.rsplit('.').next().unwrap_or(owner))
}

fn member_items(index: &Index, type_name: &str) -> Vec<CompletionItem> {
    let mut syms: Vec<&CompactSymbol> = index
        .symbols
        .iter()
        .filter(|sym| {
            let owner_match = index.s(sym.owner) == type_name
                || id_owner(index.s(sym.id)).map(|o| o == type_name).unwrap_or(false);
            owner_match && sym.name != 0
        })
        .collect();
    syms.sort_by(|a, b| {
        (a.line, index.s(a.name), index.s(a.id)).cmp(&(b.line, index.s(b.name), index.s(b.id)))
    });
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for sym in syms {
        let name = index.s(sym.name);
        let kind = index.sym_kind(sym.kind);
        let sort_text = Some(format!("{:06}_{name}", sym.line));
        push_item(
            &mut out,
            &mut seen,
            name.to_string(),
            map_kind(kind),
            Some(kind.to_string()),
            sort_text,
        );
    }
    out
}

fn module_alias_items(index: &Index, file: &str, receiver: &str, line1: u32) -> Vec<CompletionItem> {
    let imports = match index.imports_by_file.get(file) {
        Some(v) => v,
        None => return Vec::new(),
    };
    for imp in imports {
        if imp.line > line1 {
            continue;
        }
        let alias_match = !imp.alias.is_empty() && imp.alias == receiver;
        let name_first = imp.name.split('.').next().unwrap_or("");
        let name_match = !imp.name.is_empty() && name_first == receiver;
        if !(alias_match || name_match) {
            continue;
        }
        let target = match &imp.target {
            Some(t) => t,
            None => continue,
        };
        if !index.files_by_path.contains_key(target) {
            continue;
        }
        let syms = index.symbols_in_file(target);
        if syms.is_empty() {
            continue;
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for sym in syms {
            let name = index.s(sym.name);
            let sort_text = Some(format!("{:06}_{name}", sym.line));
            push_item(
                &mut out,
                &mut seen,
                name.to_string(),
                map_kind(index.sym_kind(sym.kind)),
                Some(format!("module {}", target)),
                sort_text,
            );
        }
        if !out.is_empty() {
            return out;
        }
    }
    Vec::new()
}

fn resolve_receiver_type(
    index: &Index,
    source: &str,
    lines: &[&str],
    file: &str,
    receiver: &str,
    position: Position,
) -> Option<String> {
    // a) parameter annotation of enclosing symbol
    if let Some(enc) = index.enclosing_symbol(file, position.line + 1) {
        for param in index.sym_params(enc) {
            if let Some((name, ty)) = parse_param_annotation(param) {
                if name == receiver {
                    return Some(ty);
                }
            }
        }
    }
    // b) local declarations above the cursor
    let mut found: Option<String> = None;
    let end_line0 = position.line as usize; // exclusive (lines above cursor)
    for i in 0..end_line0 {
        if let Some(line) = lines.get(i) {
            if let Some(ty) = receiver_declared_type(line, receiver) {
                found = Some(ty);
            }
        }
    }
    let _ = source;
    found
}

pub fn completion(index: &Index, root: &Path, file: &str, position: Position) -> Vec<CompletionItem> {
    let source = read_source(root, file);
    if source.is_empty() {
        // still allow symbol-based completion for files absent on disk? conservative: keep going
    }
    let offset = match index
        .files_by_path
        .get(file)
        .and_then(|fi| fi.lines.position_to_offset(&source, position))
    {
        Some(o) => o,
        None => {
            let li = LineIndex::new(&source);
            match li.position_to_offset(&source, position) {
                Some(o) => o,
                None => return Vec::new(),
            }
        }
    };
    let line_start = source[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let prefix = &source[line_start..offset];
    let mode = detect_cursor_mode(prefix);
    let lines: Vec<&str> = source.lines().collect();

    match mode {
        CursorMode::Complex => Vec::new(),
        CursorMode::Member(receiver) => {
            if let Some(ty) = resolve_receiver_type(index, &source, &lines, file, &receiver, position) {
                let members = member_items(index, &ty);
                if !members.is_empty() {
                    return members;
                }
            }
            module_alias_items(index, file, &receiver, position.line + 1)
        }
        CursorMode::Scope => {
            let mut items = Vec::new();
            let mut seen = HashSet::new();
            let line1 = position.line + 1;

            // 1. params of enclosing symbol
            let enclosing = index.enclosing_symbol(file, line1);
            if let Some(enc) = enclosing {
                for param in index.sym_params(enc) {
                    if let Some(name) = param_name(param) {
                        push_item(
                            &mut items,
                            &mut seen,
                            name,
                            CompletionItemKind::VARIABLE,
                            None,
                            None,
                        );
                    }
                }
            }

            // 2. imports visible at this line
            if let Some(imports) = index.imports_by_file.get(file) {
                for imp in imports {
                    if imp.line > line1 {
                        continue;
                    }
                    if !imp.name.is_empty() {
                        let label = if !imp.alias.is_empty() {
                            imp.alias.clone()
                        } else {
                            imp.name.clone()
                        };
                        push_item(
                            &mut items,
                            &mut seen,
                            label,
                            CompletionItemKind::TEXT,
                            None,
                            None,
                        );
                    } else if !imp.alias.is_empty() {
                        let label = imp
                            .alias
                            .split('.')
                            .next()
                            .unwrap_or(&imp.alias)
                            .to_string();
                        push_item(
                            &mut items,
                            &mut seen,
                            label,
                            CompletionItemKind::MODULE,
                            None,
                            None,
                        );
                    }
                }
            }

            // 3. symbols in the same file declared at or above cursor
            for sym in index.symbols_in_file(file) {
                if sym.line > line1 {
                    continue;
                }
                let owner = index.s(sym.owner);
                let kind = index.sym_kind(sym.kind);
                let detail = if owner.is_empty() {
                    kind.to_string()
                } else {
                    format!("{kind} in {owner}")
                };
                push_item(
                    &mut items,
                    &mut seen,
                    index.s(sym.name).to_string(),
                    map_kind(kind),
                    Some(detail),
                    None,
                );
            }

            // 4. simple local assignments in the enclosing symbol body before cursor
            let start_line1 = enclosing.map(|s| s.line.max(1)).unwrap_or(1);
            let end_line1 = line1;
            if start_line1 <= end_line1 {
                for ln in start_line1..=end_line1 {
                    if let Some(line) = lines.get((ln - 1) as usize) {
                        if let Some(name) = local_decl_name(line) {
                            push_item(
                                &mut items,
                                &mut seen,
                                name,
                                CompletionItemKind::VARIABLE,
                                None,
                                None,
                            );
                        }
                    }
                }
            }

            items
        }
    }
}

pub fn completion_resolve(index: &Index, mut item: CompletionItem) -> CompletionItem {
    if item.detail.is_some() {
        let idxs = index.symbol_indices_by_name(&item.label);
        if idxs.len() == 1 {
            let sym = &index.symbols[idxs[0] as usize];
            item.documentation = Some(Documentation::String(format!(
                "{} {}",
                index.sym_kind(sym.kind),
                index.s(sym.id)
            )));
        }
    }
    item
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::Index;
    use std::fs;
    use std::path::PathBuf;

    fn tmpdir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rg-comp-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn write(root: &Path, rel: &str, content: &str) {
        let p = root.join(rel);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(p, content).unwrap();
    }

    fn pos(line: u32, character: u32) -> Position {
        Position { line, character }
    }

    #[test]
    fn scope_completion_includes_param_import_alias_and_earlier_symbol() {
        let root = tmpdir("scope");
        let src = "fn helper() {}\nfn greet(name: String) {\n  ba\n}\n";
        write(&root, "main.rs", src);
        let json = r#"{
            "sources":[{"path":"main.rs","lang":"rust","sha256":"x"}],
            "symbols":[
                {"id":"main.rs:helper","name":"helper","owner":"","file":"main.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]},
                {"id":"main.rs:greet","name":"greet","owner":"","file":"main.rs","line":2,"end_line":4,"kind":"function","lang":"rust","params":["name: String"]}
            ],
            "imports":[
                {"file":"main.rs","line":1,"module":"m","name":"foo","alias":"bar","star":false,"target":"lib.rs","tag":"EXTRACTED"}
            ]
        }"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let items = completion(&idx, &root, "main.rs", pos(2, 4));
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"name"), "missing param: {:?}", labels);
        assert!(labels.contains(&"bar"), "missing import alias: {:?}", labels);
        assert!(labels.contains(&"helper"), "missing earlier symbol: {:?}", labels);
        // param is Variable
        let param = items.iter().find(|i| i.label == "name").unwrap();
        assert_eq!(param.kind, Some(CompletionItemKind::VARIABLE));
    }

    #[test]
    fn scope_completion_picks_up_local_assignment() {
        let root = tmpdir("local");
        let src = "fn greet() {\n  let count = 1;\n  co\n}\n";
        write(&root, "main.rs", src);
        let json = r#"{
            "sources":[{"path":"main.rs","lang":"rust","sha256":"x"}],
            "symbols":[
                {"id":"main.rs:greet","name":"greet","owner":"","file":"main.rs","line":1,"end_line":4,"kind":"function","lang":"rust","params":[]}
            ]
        }"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let items = completion(&idx, &root, "main.rs", pos(2, 4));
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert!(labels.contains(&"count"), "missing local: {:?}", labels);
    }

    #[test]
    fn member_completion_returns_class_members_for_annotated_param() {
        let root = tmpdir("member");
        let src = "fn run(box1: Box) {\n  box1.\n}\n";
        write(&root, "main.rs", src);
        let json = r#"{
            "sources":[{"path":"main.rs","lang":"rust","sha256":"x"}],
            "symbols":[
                {"id":"main.rs:run","name":"run","owner":"","file":"main.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":["box1: Box"]},
                {"id":"main.rs:Box","name":"Box","owner":"","file":"main.rs","line":10,"end_line":20,"kind":"class","lang":"rust","params":[]},
                {"id":"main.rs:Box.width","name":"width","owner":"Box","file":"main.rs","line":11,"end_line":11,"kind":"field","lang":"rust","params":[]},
                {"id":"main.rs:Box.area","name":"area","owner":"Box","file":"main.rs","line":12,"end_line":14,"kind":"method","lang":"rust","params":[]}
            ]
        }"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let items = completion(&idx, &root, "main.rs", pos(1, 7));
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(items.len(), 2, "labels: {:?}", labels);
        assert!(labels.contains(&"width"));
        assert!(labels.contains(&"area"));
        for it in &items {
            assert!(it.sort_text.is_some());
        }
    }

    #[test]
    fn unknown_receiver_returns_empty() {
        let root = tmpdir("unknown");
        let src = "fn run() {\n  unknown.\n}\n";
        write(&root, "main.rs", src);
        let json = r#"{
            "sources":[{"path":"main.rs","lang":"rust","sha256":"x"}],
            "symbols":[
                {"id":"main.rs:run","name":"run","owner":"","file":"main.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":[]},
                {"id":"main.rs:Box.width","name":"width","owner":"Box","file":"main.rs","line":10,"end_line":10,"kind":"field","lang":"rust","params":[]}
            ]
        }"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let items = completion(&idx, &root, "main.rs", pos(1, 10));
        assert!(items.is_empty(), "expected empty, got {:?}", items.iter().map(|i| &i.label).collect::<Vec<_>>());
    }

    #[test]
    fn module_alias_completion_returns_target_symbols() {
        let root = tmpdir("module");
        write(&root, "main.rs", "fn run() {\n  m.\n}\n");
        write(&root, "lib.rs", "pub fn thing() {}\npub struct Thing;\n");
        let json = r#"{
            "sources":[
                {"path":"main.rs","lang":"rust","sha256":"x"},
                {"path":"lib.rs","lang":"rust","sha256":"y"}
            ],
            "symbols":[
                {"id":"main.rs:run","name":"run","owner":"","file":"main.rs","line":1,"end_line":3,"kind":"function","lang":"rust","params":[]},
                {"id":"lib.rs:thing","name":"thing","owner":"","file":"lib.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]},
                {"id":"lib.rs:Thing","name":"Thing","owner":"","file":"lib.rs","line":2,"end_line":2,"kind":"struct","lang":"rust","params":[]}
            ],
            "imports":[
                {"file":"main.rs","line":1,"module":"lib","name":"","alias":"m","star":true,"target":"lib.rs","tag":"EXTRACTED"}
            ]
        }"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let items = completion(&idx, &root, "main.rs", pos(1, 4));
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(items.len(), 2, "labels: {:?}", labels);
        assert!(labels.contains(&"thing"));
        assert!(labels.contains(&"Thing"));
        assert!(items.iter().all(|i| i.detail.as_deref() == Some("module lib.rs")));
    }

    #[test]
    fn resolve_adds_documentation_for_unique_symbol() {
        let root = tmpdir("resolve");
        let json = r#"{
            "symbols":[
                {"id":"main.rs:greet","name":"greet","owner":"","file":"main.rs","line":1,"end_line":1,"kind":"function","lang":"rust","params":[]}
            ]
        }"#;
        let idx = Index::from_json_str(json, &root).unwrap();
        let mut item = CompletionItem::default();
        item.label = "greet".to_string();
        item.detail = Some("function".to_string());
        let resolved = completion_resolve(&idx, item);
        assert_eq!(
            resolved.documentation,
            Some(Documentation::String("function main.rs:greet".to_string()))
        );

        let mut missing = CompletionItem::default();
        missing.label = "nope".to_string();
        missing.detail = Some("function".to_string());
        let unchanged = completion_resolve(&idx, missing);
        assert!(unchanged.documentation.is_none());
    }
}
