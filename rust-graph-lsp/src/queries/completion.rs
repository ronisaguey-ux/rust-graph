use std::collections::HashSet;
use std::path::Path;

use lsp_types::{CompletionItem, CompletionItemKind, Documentation, Position};

use crate::index::{Index, Symbol};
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
    let mut syms: Vec<&Symbol> = index
        .symbols_by_id
        .values()
        .filter(|sym| {
            let owner_match = sym.owner == type_name
                || id_owner(&sym.id).map(|o| o == type_name).unwrap_or(false);
            owner_match && !sym.name.is_empty()
        })
        .collect();
    syms.sort_by(|a, b| {
        (a.line, &a.name, &a.id).cmp(&(b.line, &b.name, &b.id))
    });
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for sym in syms {
        let sort_text = Some(format!("{:06}_{}", sym.line, sym.name));
        push_item(
            &mut out,
            &mut seen,
            sym.name.clone(),
            map_kind(&sym.kind),
            Some(sym.kind.clone()),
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
            let sort_text = Some(format!("{:06}_{}", sym.line, sym.name));
            push_item(
                &mut out,
                &mut seen,
                sym.name.clone(),
                map_kind(&sym.kind),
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
        for param in &enc.params {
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
                for param in &enc.params {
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
                let detail = if sym.owner.is_empty() {
                    sym.kind.clone()
                } else {
                    format!("{} in {}", sym.kind, sym.owner)
                };
                push_item(
                    &mut items,
                    &mut seen,
                    sym.name.clone(),
                    map_kind(&sym.kind),
                    Some(detail),
                    None,
                );
            }

            // 4. simple local assignments in the enclosing symbol body before cursor
            let start_line1 = enclosing.map(|s| s.line.max(1)).unwrap_or(1);
            let end_line1 = line1;
