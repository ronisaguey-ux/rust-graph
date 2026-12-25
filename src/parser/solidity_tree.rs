//! What is Solidity's own in the tree both its readers build: `src/parser/solidity.rs`
//! from tokens and `src/deep_facts/solidity.rs` from the CST. The nodes are those
//! of D. What the tree records is in `solidity_record.rs`.
//!
//! A `Declared` as the left of a `Pair` is a key and declares nothing. An
//! `Instance` is a function with its options: `f{value: a}`.

use super::d_tree::{Expr, Module, Node, Routine, Type};
use crate::lexer::solidity_scan::{next, Raw, Sort};

/// The words, texts and operators of `text`.
fn parts(text: &[u8]) -> Vec<(Sort, &[u8])> {
    let (mut found, mut start) = (Vec::new(), 0);
    while start < text.len() {
        let Raw { sort, end, .. } = next(text, start);
        if !matches!(sort, Sort::Blank | Sort::Comment) {
            found.push((sort, &text[start..end]));
        }
        start = end;
    }
    found
}

fn joined(parts: &[(Sort, &[u8])]) -> String {
    parts.iter().map(|(_, text)| String::from_utf8_lossy(text)).collect()
}

/// `of name`: the type of a name is the path it is written as. An array, a
/// `mapping`, a function and a basic type have none.
pub(crate) fn declaration(of: &[u8], name: Option<&[u8]>, line: u32, at: u32) -> Expr {
    let Some(name) = name else { return Expr::nothing(line, at) };
    let path = joined(&parts(of));
    let basic = path.starts_with(char::is_lowercase) && !path.contains('.');
    let of = if basic || path.contains(['[', '(']) { Node::Constant } else { Node::Name(path) };
    Expr::typed(Expr::new(of, line, line), name, at)
}

/// `import "a"`, `import "a" as b`, `import * as b from "a"`,
/// `import {b, c as d} from "a"`
pub(crate) fn import(text: &[u8]) -> Node {
    let parts = parts(text);
    let path = parts.iter().find(|(sort, _)| *sort == Sort::Text).map(|(_, text)| bare(text)).unwrap_or_default();
    let module = |name: String, alias: String| Module { path: path.clone(), open: alias.is_empty(), name, alias, shown: false };
    let words: Vec<(Sort, &[u8])> = parts.iter().skip(1).filter(|(sort, _)| *sort != Sort::Text).copied().collect();
    let renamed = |words: &[(Sort, &[u8])]| words.iter().position(|(_, word)| *word == b"as").map(|at| joined(&words[at + 1..]));
    let modules = match words.split_first() {
        Some(((_, b"{"), names)) => {
            let names = names.split(|(_, word)| *word == b"}").next().unwrap_or_default();
            let names = names.split(|(_, word)| *word == b",").filter(|name| !name.is_empty());
            names.map(|name| module(joined(&name[..1]), renamed(name).unwrap_or_else(|| joined(&name[..1])))).collect()
        }
        _ => {
            let words = words.split(|(_, word)| *word == b"from").next().unwrap_or_default();
            vec![module(String::new(), renamed(words).unwrap_or_default())]
        }
    };
    Node::Import(modules)
}

/// What stands between the quotes.
fn bare(text: &[u8]) -> String {
    String::from_utf8_lossy(&text[1..text.len() - 1]).into_owned()
}

/// `using A for B`, `using {f, A.g as +} for B`: the functions of the library,
/// or each function that is named, may be called on a `B`. The resolver knows
/// the type `B` of the name `using A for B`.
pub(crate) fn using(text: &[u8], line: u32) -> Node {
    let parts = parts(text);
    let mut sides = parts.split(|(_, word)| *word == b"for").map(|side| {
        let kept = side.iter().filter(|(_, word)| !matches!(*word, b"using" | b"{" | b"}" | b"global"));
        kept.copied().collect::<Vec<(Sort, &[u8])>>()
    });
    let (used, of) = (sides.next().unwrap_or_default(), joined(&sides.next().unwrap_or_default()));
    let paths = used.split(|(_, word)| *word == b",").map(|path| joined(path.split(|(_, word)| *word == b"as").next().unwrap_or_default()));
    let declared = paths.filter(|path| !path.is_empty()).map(|path| {
        let name = format!("using {path} for {of}");
        Expr::typed(Expr::new(Node::Name(of.clone()), line, line), name.as_bytes(), line)
    });
    Node::Body(declared.collect())
}

/// `op inner`: `delete a` stores nothing into `a`.
pub(crate) fn prefixed(op: &[u8], inner: Expr, line: u32, end: u32) -> Expr {
    match op {
        b"delete" => Expr { line, ..Expr::assign(b"=", inner, Expr::nothing(end, end)) },
        _ => inner.marked(op, line, end),
    }
}

/// `callee(args)`. A basic type only converts what it gets.
pub(crate) fn call(callee: Expr, mut args: Vec<Expr>, end: u32) -> Expr {
    let line = callee.line;
    if matches!(callee.node, Node::Constant) {
        return Expr::new(Node::Merge(args), line, end);
    }
    if let [Expr { node: Node::Merge(fields), .. }] = &mut args[..] {
        if !fields.is_empty() && fields.iter().all(|field| matches!(field.node, Node::Pair(..))) {
            args = std::mem::take(fields);
        }
    }
    match callee.node {
        Node::Instance(callee, options) => {
            args.extend(options);
            Expr::new(Node::Call(callee, args), line, end)
        }
        node => Expr::call(Expr { node, ..callee }, args, end),
    }
}

/// `a, b := c` stores into both.
pub(crate) fn listed(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    match items.pop() {
        Some(Expr { node: Node::Assign(last, value, reads), .. }) if !items.is_empty() => {
            items.push(*last);
            Expr::new(Node::Assign(Box::new(Expr::new(Node::Merge(items), line, line)), value, reads), line, end)
        }
        last => {
            items.extend(last);
            Expr::list(items, true, line, end)
        }
    }
}

/// What stands between the name of a function and its body.
#[derive(Default)]
pub(crate) struct Signature {
    pub params: Vec<Expr>,
    /// The modifiers, and the constructors of the bases.
    pub around: Vec<Expr>,
    pub results: Vec<Expr>,
    /// `public`, `external`
    pub shown: bool,
}

impl Signature {
    pub(crate) fn attribute(&mut self, text: &[u8]) {
        self.shown |= matches!(text, b"public" | b"external");
    }

    /// The function. A result with a name is what it hands on at its end.
    pub(crate) fn define(self, name: Option<&[u8]>, body: Option<Expr>, line: u32, end: u32) -> Expr {
        let name = name.map_or("fallback".into(), String::from_utf8_lossy).into_owned();
        let mut results = Vec::new();
        self.results.iter().for_each(|result| result.names(&mut results));
        let runs = |modifier: Expr| match modifier.node {
            Node::Call(..) => modifier,
            _ => Expr { end: modifier.end, ..call(modifier, Vec::new(), line) },
        };
        let mut found: Vec<Expr> = self.results.into_iter().chain(self.around.into_iter().map(runs)).collect();
        let returned = match body.as_ref().map(|body| &body.node) {
            Some(Node::Body(items)) => matches!(items.last(), Some(Expr { node: Node::Return(_), .. })),
            _ => true,
        };
        found.extend(body);
        if !returned && !results.is_empty() {
            let names = results.into_iter().map(|name| Expr::new(Node::Name(name), end, end)).collect();
            found.push(Expr::new(Node::Return(Some(Box::new(Expr::new(Node::Merge(names), end, end)))), end, end));
        }
        let routine = Routine { name: Some(name), params: self.params, body: found, silent: false };
        Expr { shown: self.shown, ..Expr::new(Node::Routine(Box::new(routine)), line, end) }
    }
}

/// `contract`, `struct`, `event` and their like.
pub(crate) fn contained(name: Option<&[u8]>, bases: Vec<Expr>, body: Vec<Expr>) -> Node {
    let name = name.map(|name| String::from_utf8_lossy(name).into_owned());
    Node::Type(Box::new(Type { name, bases, body }))
}

/// `try value returns (results) { ... }`: what is tried, and what it hands on.
pub(crate) fn tried(value: Option<Expr>, results: Vec<Expr>, body: Option<Expr>, line: u32, end: u32) -> Expr {
    let value = value.map(|value| match results.is_empty() {
        true => Expr::new(Node::Merge(vec![value]), line, line),
        false => Expr { line, ..Expr::assign(b"=", Expr::new(Node::Merge(results), line, line), value) },
    });
    Expr::body(value.into_iter().chain(body).collect(), line, end)
}
