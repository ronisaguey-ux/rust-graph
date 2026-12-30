//! What both readers of Awk make of its shapes. The tree is that of `d_tree.rs`.

use super::d_tree::{Expr, Module, Node, Routine, Type};
use super::r_record::unquote;

/// The line that is being read, and with `[]` its fields.
const RECORD: &str = "$0";

fn text(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

fn record(line: u32) -> Expr {
    Expr::new(Node::Name(RECORD.to_string()), line, line)
}

/// `name(args)`
fn applied(name: &[u8], args: Vec<Expr>, line: u32, end: u32) -> Expr {
    Expr::call(Expr::new(Node::Name(text(name)), line, line), args, end)
}

/// `a`, and `a::b` in the namespace `a`. What all files share is in `awk`.
pub(crate) fn named(name: &[u8], line: u32) -> Expr {
    if let Some(pos) = name.iter().position(|&byte| byte == b':') {
        if name.get(pos + 1) == Some(&b':') {
            let (space, rest) = (&name[..pos], &name[pos + 2..]);
            if space == b"awk" {
                return Expr::new(Node::Name(text(rest)), line, line);
            }
            return Expr::member(Expr::new(Node::Name(text(space)), line, line), rest, line);
        }
    }
    Expr::new(Node::Name(text(name)), line, line)
}

/// `$n`: a field of the line, and with `$0` all of it.
pub(crate) fn field(inner: Expr, whole: bool, line: u32, end: u32) -> Expr {
    if whole {
        return record(line);
    }
    Expr::new(Node::Index(Box::new(record(line)), vec![inner]), line, end)
}

/// `op inner`. `@a(b)` calls the function whose name is in `a`.
pub(crate) fn prefixed(op: &[u8], inner: Expr, line: u32, end: u32) -> Expr {
    match inner.node {
        Node::Call(callee, args) if op == b"@" => Expr::new(Node::Instance(callee, args), line, end),
        node => Expr { node, ..inner }.marked(op, line, end),
    }
}

/// The text inside a string literal token, if the token is one.
pub(crate) fn string_text(raw: &[u8]) -> Option<String> {
    (raw.len() >= 2 && raw.first() == Some(&b'"') && raw.last() == Some(&b'"')).then(|| unquote(raw))
}

/// `length`
pub(crate) fn bare(name: &[u8], line: u32) -> Expr {
    Expr::call(named(name, line), vec![record(line)], line)
}

/// `print a, b > c`: without a value it prints the line.
pub(crate) fn printed(word: &[u8], mut values: Vec<Expr>, to: Vec<Expr>, line: u32, end: u32) -> Expr {
    if values.is_empty() {
        values.push(record(line));
    }
    values.extend(to);
    applied(word, values, line, end)
}

/// `getline target < from`, `from | getline target`
pub(crate) fn got(target: Option<Expr>, from: Option<Expr>, line: u32, end: u32) -> Expr {
    let read = applied(b"getline", from.into_iter().collect(), line, end);
    Expr::new(Node::Assign(Box::new(target.unwrap_or_else(|| record(line))), Box::new(read), false), line, end)
}

/// `exit a`
pub(crate) fn exit(value: Option<Expr>, line: u32, end: u32) -> Expr {
    applied(b"exit", value.into_iter().collect(), line, end)
}

/// `test { body }`: without a body it prints the line.
pub(crate) fn rule(test: Vec<Expr>, body: Option<Expr>, line: u32, end: u32) -> Expr {
    let test = Expr::list(test, false, line, end);
    let body = body.unwrap_or_else(|| applied(b"print", vec![record(end)], end, end));
    Expr::new(Node::Branch(vec![(Some(test), body)]), line, end)
}

/// `function name(params) { body }`
pub(crate) fn routine(name: Option<&[u8]>, params: Vec<Expr>, body: Option<Expr>, line: u32, end: u32) -> Expr {
    let of = Routine { name: name.map(text), params, body: body.into_iter().collect(), silent: false };
    Expr::new(Node::Routine(Box::new(of)), line, end)
}

/// `@include "a.awk"`, `@load "a"`, `@namespace "a"`
pub(crate) fn directive(source: &[u8]) -> Node {
    let quote = source.iter().position(|byte| *byte == b'"').unwrap_or(source.len());
    let (word, path) = (&source[..quote], unquote(&source[quote..]));
    if word.starts_with(b"@namespace") {
        let name = (path != "awk").then_some(path);
        return Node::Type(Box::new(Type { name, ..Type::default() }));
    }
    if path.is_empty() {
        return Node::Constant;
    }
    let open = word.starts_with(b"@include");
    // What is loaded is compiled.
    let path = if open { path } else { format!("{path}.so") };
    Node::Import(vec![Module { alias: path.clone(), path, open, ..Module::default() }])
}

/// The program. What follows a `@namespace` is in it, up to the next one.
pub(crate) fn program(items: Vec<Expr>, end: u32) -> Expr {
    let mut all: Vec<Expr> = Vec::new();
    let mut space: Option<(Type, u32, u32)> = None;
    let close = |space: Option<(Type, u32, u32)>, all: &mut Vec<Expr>| {
        all.extend(space.map(|(of, line, end)| Expr::new(Node::Type(Box::new(of)), line, end)));
    };
    for item in items {
        match (item.node, &mut space) {
            (Node::Type(of), _) => {
                close(space.take(), &mut all);
                space = of.name.is_some().then_some((*of, item.line, item.end));
            }
            (node, Some((of, _, last))) => {
                *last = item.end;
                of.body.push(Expr { node, ..item });
            }
            (node, None) => all.push(Expr { node, ..item }),
        }
    }
    close(space, &mut all);
    Expr::body(all, 1, end)
}
