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

/// The operator of Haskell that does the same.
fn known(name: &str) -> &str {
    match name {
        "|>" => "&",
        "<|" => "$",
        "<<" => ".",
        "::" => ":",
        "//" => "/",
        _ => name,
    }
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

fn chain(values: Vec<Expr>, line: u32, end: u32) -> Expr {
    if values.len() < 2 {
        return values.into_iter().next().unwrap_or_else(|| Expr::nothing(line, end));
    }
    let (mut items, mut parts) = (Vec::new(), vec![Vec::new()]);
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
    let mut values: Vec<Expr> = Vec::new();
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

/// What stands between two commas of `items`.
fn parts(items: Vec<Item>) -> Vec<Vec<Item>> {
    let mut parts = vec![Vec::new()];
    for item in items {
        match item {
            Item::Comma => parts.push(Vec::new()),
            item => parts.last_mut().expect("one part is always open").push(item),
        }
    }
    parts
}

/// `(a, b)`, `[a, b]`
pub(crate) fn group(items: Vec<Item>) -> Node {
    let part = |part: Vec<Item>| {
        let mut values = part.into_iter().filter_map(|item| match item {
            Item::Value(value) => Some(value),
            Item::All(line) => Some(Expr::new(Node::All, line, line)),
            _ => None,
        });
        let first = values.next()?;
        let rest: Vec<Expr> = values.collect();
        if rest.is_empty() {
            return Some(first);
        }
        let (line, end) = (first.line, rest[rest.len() - 1].end);
        Some(Expr::new(Node::Items([first].into_iter().chain(rest).collect()), line, end))
    };
    Node::Items(parts(items).into_iter().filter_map(part).collect())
}

/// `{a = 1}`, `{r | a = 1}`, `{a, b}`
pub(crate) fn record(items: Vec<Item>, line: u32) -> Node {
    let (mut base, mut fields) = (None, Vec::new());
    for part in parts(items) {
        let mut values = Vec::new();
        for item in part {
            match item {
                Item::Bar if fields.is_empty() && base.is_none() => base = values.pop(),
                Item::Value(value) => values.push(value),
                _ => {}
            }
        }
        let mut values = values.into_iter();
        if let Some(Expr { node: Node::Name(name), .. }) = values.next() {
            fields.push((name, values.next()));
        }
    }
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
