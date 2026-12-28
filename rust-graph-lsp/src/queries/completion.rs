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
