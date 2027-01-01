//! What is Groovy's own in the tree both its readers build: `src/parser/groovy.rs`
//! from tokens and `src/deep_facts/groovy.rs` from the CST. The nodes are those of
//! D. What the tree records is in `groovy_record.rs`.
//!
//! A `Declared` as the left of a `Pair` is a key and declares nothing.

use super::d_tree::{name, Expr, Module, Node, Routine, Type};

/// The path of a type: `a.B` for `a.B<C>[]`. A basic type has none, nor has
/// `A | B`.
fn class(text: &[u8]) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    if text.is_ascii() {
        // Fast path: skip primitives / lowercase keywords (`void`, `def`, `int`, etc.)
        // without allocating when there is no dot in the type text.
        let mut first_non_ws = None;
        let mut has_dot = false;
        let mut simple = true;
        for &b in text {
            if b == b'|' {
                return None;
            }
            if b == b'.' {
                has_dot = true;
            } else if b == b'<' || b == b'>' || b == b'[' || b == b']' || b.is_ascii_whitespace() {
                simple = false;
            }
            if first_non_ws.is_none() && !b.is_ascii_whitespace() {
                first_non_ws = Some(b);
            }
        }
        let first = first_non_ws?;
        if !has_dot && first.is_ascii_lowercase() {
            return None;
        }
        if simple {
            let s = std::str::from_utf8(text).ok()?;
            let trimmed = s.trim_end_matches('.');
            let named = trimmed.as_bytes().first().is_some_and(u8::is_ascii_uppercase);
            return (named || trimmed.contains('.')).then(|| trimmed.to_string());
        }
        let mut path = String::with_capacity(text.len());
        let mut depth = 0i32;
        for &b in text {
            match b {
                b'<' => depth += 1,
                b'>' => depth -= 1,
                _ if depth > 0 || b.is_ascii_whitespace() => {}
                _ => path.push(b as char),
            }
        }
        let trimmed = path.trim_end_matches(['[', ']', '.']);
        let named = trimmed.as_bytes().first().is_some_and(u8::is_ascii_uppercase);
        return (named || trimmed.contains('.')).then(|| trimmed.to_string());
    }
    let (mut path, mut depth) = (String::new(), 0);
    for ch in String::from_utf8_lossy(text).chars() {
        match ch {
            '<' => depth += 1,
            '>' => depth -= 1,
            '|' => return None,
            _ if depth > 0 || ch.is_whitespace() => {}
            _ => path.push(ch),
        }
    }
    let path = path.trim_end_matches(['[', ']', '.']);
    let named = path.starts_with(|first: char| first.is_alphabetic()) && !path.starts_with(|first: char| first.is_lowercase());
    (named || path.contains('.')).then(|| path.to_string())
}

/// The word itself, or what stands between its quotes.
pub(crate) fn bare(text: &[u8]) -> &[u8] {
    match text {
        [b'"', b'"', b'"', inner @ .., b'"', b'"', b'"'] | [b'\'', b'\'', b'\'', inner @ .., b'\'', b'\'', b'\''] => inner,
        [b'"', inner @ .., b'"'] | [b'\'', inner @ .., b'\''] => inner,
        _ => text,
    }
}

pub(crate) fn kind(text: &[u8], line: u32) -> Expr {
    class(text).map_or_else(|| Expr::nothing(line, line), |path| Expr::new(Node::Name(path), line, line))
}

/// `Type name(params) { ... }`: keeps a declared class return type in
/// `Node::Instance` so callers in the same file can infer it.
pub(crate) fn method(name: Option<String>, of: &[u8], params: Vec<Expr>, body: Option<Expr>, line: u32, end: u32) -> Expr {
    let routine = Node::Routine(Box::new(Routine {
        name,
        params,
        body: body.into_iter().collect(),
        silent: of == b"void",
    }));
    match class(of) {
        Some(ty) => Expr::new(
            Node::Instance(Box::new(Expr::new(routine, line, end)), vec![Expr::new(Node::Name(ty), line, end)]),
            line,
            end,
        ),
        None => Expr::new(routine, line, end),
    }
}

/// `$a.b`, `@a.b`: the words after the first byte.
pub(crate) fn reference(text: &[u8], line: u32) -> Expr {
    let mut parts = text[1..].split(|byte| *byte == b'.');
    let first = Expr::new(name(parts.next().unwrap_or_default()), line, line);
    parts.fold(first, |base, part| Expr::member(base, part, line))
}

/// `@a.B`, and `@a.B(c, d = e)`, which makes one.
pub(crate) fn annotation(text: &[u8], args: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let of = if text.iter().any(u8::is_ascii_whitespace) {
        let compact: Vec<u8> = text.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect();
        reference(&compact, line)
    } else {
        reference(text, line)
    };
    match args {
        Some(args) => Expr::call(of, args, end),
        None => of,
    }
}

/// `import static a.b.C.*`, `import a.b.C as D`
pub(crate) fn import(text: &[u8]) -> Node {
    let text = String::from_utf8_lossy(text);
    let mut words = text.split_whitespace().skip(1).filter(|word| *word != "static");
    let mut path = String::new();
    let alias = loop {
        match words.next() {
            Some("as") => break words.next(),
            Some(word) => path.push_str(word),
            None => break None,
        }
    };
    let (path, open) = path.strip_suffix(".*").map_or((&path[..], false), |path| (path, true));
    let last = path.rsplit('.').next().unwrap_or_default();
    let alias = if open { "" } else { alias.unwrap_or(last) };
    Node::Import(vec![Module { path: path.to_string(), alias: alias.to_string(), open, ..Module::default() }])
}

/// `${ ... }`: a value, or statements that result in one.
pub(crate) fn interpolated(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    match items.len() {
        1 => items.remove(0),
        _ => closure(Vec::new(), items, line, end),
    }
}

/// `{ a -> b }`, and `a -> b`.
pub(crate) fn closure(params: Vec<Expr>, mut body: Vec<Expr>, line: u32, end: u32) -> Expr {
    if let [Expr { node: Node::Routine(inner), .. }] = &mut body[..] {
        if inner.name.is_none() && inner.params.is_empty() && !params.is_empty() {
            body = std::mem::take(&mut inner.body);
        }
    }
    Expr::new(Node::Routine(Box::new(Routine { params, body, ..Routine::default() })), line, end)
}

/// `callee closure`: one more argument of the call before it.
pub(crate) fn trailed(callee: Expr, closure: Expr) -> Expr {
    let (line, end) = (callee.line, closure.end);
    match callee.node {
        Node::Call(inner, mut args) => {
            args.push(closure);
            Expr::new(Node::Call(inner, args), line, end)
        }
        _ => Expr::call(callee, vec![closure], end),
    }
}

/// `callee args`, without brackets.
pub(crate) fn commanded(callee: Expr, mut args: Vec<Expr>, end: u32) -> Expr {
    // `task a(b) { ... }` in a build script declares `a`.
    if matches!(&callee.node, Node::Name(name) if name == "task") && !args.is_empty() {
        let first = args.remove(0);
        let rest = match first.node {
            Node::Call(name, rest) if matches!(name.node, Node::Name(_)) => rest,
            Node::Name(_) => Vec::new(),
            node => vec![Expr::new(node, first.line, first.end)],
        };
        args.splice(0..0, rest);
    }
    Expr::call(callee, args, end)
}

/// `new A(b) { ... }`, `new A[b]`: only the first makes an `A`.
pub(crate) fn created(of: &[u8], args: Option<Vec<Expr>>, body: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let of = || kind(of, line);
    let made = args.map(|args| Expr::call(of(), args, end));
    match body {
        Some(body) => {
            let mut sides: Vec<Expr> = made.into_iter().collect();
            sides.push(nested(vec![of()], body, line, end));
            Expr::new(Node::Merge(sides), line, end)
        }
        None => made.unwrap_or_else(|| Expr::nothing(line, end)),
    }
}

/// `A(b) { ... }` in an `enum`.
pub(crate) fn item(mut args: Vec<Expr>, body: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    args.extend(body.map(|body| nested(Vec::new(), body, line, end)));
    Expr::new(Node::Merge(args), line, end)
}

/// A type without a name.
fn nested(bases: Vec<Expr>, body: Vec<Expr>, line: u32, end: u32) -> Expr {
    Expr::new(Node::Type(Box::new(Type { name: Some(format!("<anonymous>@{line}")), bases, body })), line, end)
}

/// `throw a`, `assert a : b`: no method results in what they read.
pub(crate) fn checked(sides: Vec<Expr>, line: u32, end: u32) -> Node {
    Node::Body(vec![Expr::new(Node::Merge(sides), line, end), Expr::nothing(end, end)])
}

/// `inner` marked by a prefix or postfix operator. A cast `(Type) inner` or
/// `inner as Type` preserves its target type in `Node::Instance` so assignments
/// and member calls can infer the type without emitting the type as a value.
pub(crate) fn marked(inner: Expr, op: &[u8], line: u32, end: u32) -> Expr {
    let cast = op
        .strip_prefix(b"as")
        .filter(|rest| rest.first().is_some_and(|byte| byte.is_ascii_whitespace()))
        .or_else(|| op.strip_prefix(b"(").and_then(|rest| rest.strip_suffix(b")")));
    if let Some(ty) = cast.and_then(class) {
        return Expr::new(Node::Instance(Box::new(inner), vec![Expr::new(Node::Name(ty), line, end)]), line, end);
    }
    inner.marked(op, line, end)
}

/// The name of a method or a type.
pub(crate) fn text_of(name: &[u8]) -> String {
    String::from_utf8_lossy(bare(name)).into_owned()
}
