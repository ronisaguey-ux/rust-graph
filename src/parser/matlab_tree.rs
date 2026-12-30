//! What is MATLAB's own in the tree both its readers build: `src/parser/matlab.rs`
//! from tokens and `src/deep_facts/matlab.rs` from the CST. The nodes are those
//! of D. What the tree records is in `matlab_record.rs`.
//!
//! `a(b)` is a `Call` even if it picks an element: only the function around it
//! says which it is. `@a` is an `Instance` of `a`, and `a@b` one of `b` with the
//! name `a`. The body of a function starts with the names of its results. A
//! method that belongs to its class and to no object is `silent`.

use super::d_tree::{Expr, Node, Routine, Type};
use crate::lexer::matlab_scan::scan;

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

/// The words of `a.b`, without the blanks and the comments between them.
fn words(raw: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let byte = raw[i];
        if byte == b'%' || byte == b'#' || raw[i..].starts_with(b"...") {
            while i < raw.len() && raw[i] != b'\n' {
                i += 1;
            }
        } else if starts_word(byte) {
            let start = i;
            i += 1;
            while i < raw.len() && in_word(raw[i]) {
                i += 1;
            }
            out.push(&raw[start..i]);
        } else {
            i += 1;
        }
    }
    out
}

fn name(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw).into_owned()
}

/// `a`
pub(crate) fn named(raw: &[u8], line: u32) -> Expr {
    Expr::new(Node::Name(name(raw)), line, line)
}

/// `a.b`
fn path(words: &[&[u8]], line: u32) -> Expr {
    let (first, rest) = words.split_first().map_or((&b""[..], words), |(first, rest)| (*first, rest));
    rest.iter().fold(named(first, line), |base, word| Expr::new(Node::Member(Box::new(base), name(word), line), line, line))
}

/// The name of a base.
pub(crate) fn base(raw: &[u8], line: u32) -> Expr {
    path(&words(raw), line)
}

/// `@a.b`, and `a@b.c` for the function `a` of the base `b.c`.
pub(crate) fn handle(raw: &[u8], line: u32) -> Expr {
    let words = words(raw);
    let own = usize::from(!raw.starts_with(b"@")).min(words.len());
    let (method, of) = words.split_at(own);
    let method = method.iter().map(|method| named(method, line)).collect();
    Expr::new(Node::Instance(Box::new(path(of, line)), method), line, line)
}

/// `-a`, `a'`, and `a++`, which stores into `a`.
pub(crate) fn marked(op: &[u8], inner: Expr, line: u32, end: u32) -> Expr {
    match op {
        b"++" | b"--" => Expr::new(Node::Assign(Box::new(inner), Box::new(Expr::nothing(line, end)), true), line, end),
        _ => Expr { line, end, ..inner },
    }
}

/// `a(b)`
pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
    Expr::call(callee, args, end)
}

/// `a{b}`, `a.(b)`
pub(crate) fn element(base: Expr, inner: Vec<Expr>, end: u32) -> Expr {
    let line = base.line;
    Expr::new(Node::Index(Box::new(base), inner), line, end)
}

/// `hold on`: what it is given is text.
pub(crate) fn command(name: &[u8], line: u32) -> Expr {
    Expr::call(named(name, line), Vec::new(), line)
}

/// A name that may be given a value where it is declared: a parameter, a global,
/// a property. It is weak, since the name may hold another one.
pub(crate) fn field(raw: &[u8], value: Option<Expr>, line: u32) -> Expr {
    let declared = Expr::new(Node::Declared(None, words(raw).iter().map(|word| name(word)).collect::<Vec<String>>().join(".")), line, line);
    match value {
        Some(value) => Expr::assign(b"+=", declared, value),
        None => declared,
    }
}

/// `function [outputs] = name (params) body end`
pub(crate) fn routine(outputs: Vec<Expr>, name: Option<&[u8]>, params: Vec<Expr>, body: Expr, line: u32, end: u32) -> Expr {
    let name = name.map(|name| words(name).last().map_or_else(String::new, |word| self::name(word)));
    let outputs = Expr::new(Node::Merge(outputs), line, line);
    let routine = Routine { name: Some(name.unwrap_or_default()), params, body: vec![outputs, body], silent: false };
    Expr::new(Node::Routine(Box::new(routine)), line, end)
}

/// `@(params) value`
pub(crate) fn closure(params: Vec<Expr>, value: Option<Expr>, line: u32, end: u32) -> Expr {
    let routine = Routine { name: None, params, body: value.into_iter().collect(), silent: false };
    Expr::new(Node::Routine(Box::new(routine)), line, end)
}

/// `classdef name < bases body end`
pub(crate) fn class(name: Option<&[u8]>, bases: Vec<Expr>, body: Expr, line: u32, end: u32) -> Expr {
    let of = Type { name: name.map(self::name), bases, body: vec![body] };
    Expr::new(Node::Type(Box::new(of)), line, end)
}

/// `methods (Static)`: true if they belong to no object.
fn is_static(attributes: &[u8]) -> bool {
    if !attributes.windows(6).any(|window| window.eq_ignore_ascii_case(b"static")) {
        return false;
    }
    let code = scan(attributes).code;
    let text = |index: usize| code.get(index).map_or(&b""[..], |token| &attributes[token.start..token.end]);
    let found = (1..code.len()).find(|index| text(*index).eq_ignore_ascii_case(b"static"));
    found.is_some_and(|at| !matches!(text(at - 1), b"~" | b"!") && !(text(at + 1) == b"=" && text(at + 2) == b"false"))
}

/// `properties (attributes) items end`. An event and a value of an enumeration
/// name nothing that runs.
pub(crate) fn members(word: &[u8], attributes: &[u8], mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    match word {
        b"methods" => {
            items.retain(|item| matches!(item.node, Node::Routine(_)));
            let free = is_static(attributes);
            for item in &mut items {
                if let Node::Routine(routine) = &mut item.node {
                    routine.silent = free;
                }
            }
        }
        b"properties" | b"arguments" => {}
        _ => items.clear(),
    }
    Expr::body(items, line, end)
}
