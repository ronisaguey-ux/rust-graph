//! What both readers of Elm build their tree with: `src/parser/elm.rs` from
//! tokens and `src/deep_facts/elm.rs` from the CST.
//!
//! The tree is that of Haskell, in `haskell_tree.rs`, and `haskell_record.rs`
//! records it. What Elm writes in another way becomes what Haskell writes: its
//! pipes and compositions, a field of a value, the names a module exposes.

use super::haskell_tree::{Arm, Clause, Expr, Imported, Node};

/// What stands in an expression.
pub(crate) enum Piece {
    Value(Expr),
    /// The `.name` after a bracket.
    Field,
    /// The name after `as`.
    As(Expr),
    /// A mark that leaves the values around it the same.
    Other,
}

/// What stands in a bracket.
pub(crate) enum Item {
    Value(Expr),
    Comma,
    Bar,
    /// `..`, and its line.
    All(u32),
    Other,
}

/// The operator of Haskell that does the same, when spelled differently.
fn mapped(name: &str) -> Option<&'static str> {
    match name {
        "|>" => Some("&"),
        "<|" => Some("$"),
        "<<" => Some("."),
        "::" => Some(":"),
        "//" => Some("/"),
        _ => None,
    }
}

/// The operator of Haskell that does the same.
fn known(name: &str) -> &str {
    mapped(name).unwrap_or(name)
}

fn operator(name: &str, line: u32) -> Expr {
    Expr::operator(name.as_bytes(), line)
}

/// Adds `f >> g >> h`, in `parts`, as `h . g . f`.
fn composed(parts: &mut Vec<Vec<Expr>>, items: &mut Vec<Expr>) {
    for (at, part) in std::mem::take(parts).into_iter().rev().enumerate() {
        if at > 0 {
            let line = part.first().map_or(0, |first| first.line);
            items.push(operator(".", line));
        }
        items.extend(part);
    }
}

fn chain(mut values: Vec<Expr>, line: u32, end: u32) -> Expr {
    if values.len() < 2 {
        let mut expr = values.into_iter().next().unwrap_or_else(|| Expr::nothing(line, end));
        if let Node::Operator(name) = &mut expr.node {
            if let Some(replacement) = mapped(name) {
                name.clear();
                name.push_str(replacement);
            }
        }
        return expr;
    }
    if !values.iter().any(|value| matches!(&value.node, Node::Operator(name) if name == ">>")) {
        for value in &mut values {
            if let Node::Operator(name) = &mut value.node {
                if let Some(replacement) = mapped(name) {
                    name.clear();
                    name.push_str(replacement);
                }
            }
        }
        return Expr::new(Node::Chain(values), line, end);
    }
    let (mut items, mut parts) = (Vec::with_capacity(values.len()), vec![Vec::new()]);
    for value in values {
        let Node::Operator(name) = &value.node else {
            parts.last_mut().expect("one part is always open").push(value);
            continue;
        };
        if name != ">>" {
            composed(&mut parts, &mut items);
            items.push(operator(known(name), value.line));
        }
        parts.push(Vec::new());
    }
    composed(&mut parts, &mut items);
    Expr::new(Node::Chain(items), line, end)
}

/// Values and what stands between them.
pub(crate) fn expression(pieces: Vec<Piece>, line: u32, end: u32) -> Expr {
    let mut values: Vec<Expr> = Vec::with_capacity(pieces.len());
    for piece in pieces {
        match piece {
            Piece::Value(value) => values.push(value),
            Piece::Field => {
                // A part of a value: not the value, and nothing that it is handed.
                if let Some(base) = values.pop() {
                    let (line, end) = (base.line, base.end);
                    values.push(Expr::new(Node::Items(vec![base, Expr::nothing(end, end)]), line, end));
                }
            }
            Piece::As(name) => {
                let end = name.end;
                let pattern = chain(std::mem::take(&mut values), line, end);
                values.push(Expr::new(Node::As(Box::new(name), Box::new(pattern)), line, end));
            }
            Piece::Other => {}
        }
    }
    chain(values, line, end)
}

/// `(a, b)`, `[a, b]`
pub(crate) fn group(items: Vec<Item>) -> Node {
    let mut out = Vec::new();
    let mut values: Vec<Expr> = Vec::new();
    let flush = |values: &mut Vec<Expr>, out: &mut Vec<Expr>| match values.len() {
        0 => {}
        1 => out.push(values.pop().expect("one value")),
        _ => {
            let (line, end) = (values[0].line, values[values.len() - 1].end);
            out.push(Expr::new(Node::Items(std::mem::take(values)), line, end));
        }
    };
    for item in items {
        match item {
            Item::Comma => flush(&mut values, &mut out),
            Item::Value(value) => values.push(value),
            Item::All(line) => values.push(Expr::new(Node::All, line, line)),
            _ => {}
        }
    }
    flush(&mut values, &mut out);
    Node::Items(out)
}

/// `{a = 1}`, `{r | a = 1}`, `{a, b}`
pub(crate) fn record(items: Vec<Item>, line: u32) -> Node {
    let (mut base, mut fields) = (None, Vec::new());
    let mut values: Vec<Expr> = Vec::new();
    let flush = |values: &mut Vec<Expr>, fields: &mut Vec<(String, Option<Expr>)>| {
        let mut iter = values.drain(..);
        if let Some(Expr { node: Node::Name(name), .. }) = iter.next() {
            fields.push((name, iter.next()));
        }
    };
    for item in items {
        match item {
            Item::Comma => flush(&mut values, &mut fields),
            Item::Bar if fields.is_empty() && base.is_none() => base = values.pop(),
            Item::Value(value) => values.push(value),
            _ => {}
        }
    }
    flush(&mut values, &mut fields);
    Node::Record(Box::new(base.unwrap_or_else(|| Expr::nothing(line, line))), fields)
}

/// The names in `exposing (...)`; none if it is all of them.
fn exposed(names: Option<Expr>) -> Option<Expr> {
    names.filter(|names| !matches!(&names.node, Node::Items(items) if matches!(items[..], [Expr { node: Node::All, .. }])))
}

pub(crate) fn module(names: Option<Expr>) -> Node {
    Node::Module(exposed(names).map(Box::new))
}

/// Without an `exposing` only names with the module before them are found.
pub(crate) fn import(module: String, alias: Option<String>, names: Option<Expr>) -> Node {
    let qualified = names.is_none();
    Node::Import(Box::new(Imported { module, alias, qualified, hiding: false, names: exposed(names) }))
}

/// `head = value`, `head : type`; `infix left 5 (|=) = keeper` as well.
pub(crate) fn equation(head: Option<Expr>, typed: bool, value: Option<Expr>, line: u32, end: u32) -> Expr {
    let arms = value.into_iter().map(|value| Arm { tests: Vec::new(), value }).collect();
    Expr::equation(head.into_iter().collect(), typed, Clause { arms, ..Clause::default() }, line, end)
}

pub(crate) fn alternative(head: Expr, value: Option<Expr>) -> Clause {
    let arms = value.into_iter().map(|value| Arm { tests: Vec::new(), value }).collect();
    Clause { head: Some(head), arms, inner: Vec::new() }
}

/// `if a then b else if c then d else e`: the tests with their values, and the
/// last value.
pub(crate) fn branches(arms: Vec<(Expr, Expr)>, other: Option<Expr>) -> Node {
    let arms = arms.into_iter().map(|(test, value)| Arm { tests: vec![test], value });
    let other = other.map(|value| Arm { tests: Vec::new(), value });
    Node::If(arms.chain(other).collect())
}
