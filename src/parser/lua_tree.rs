//! What is Lua's own in the tree both its readers build: `src/parser/lua.rs` from
//! tokens and `src/deep_facts/lua.rs` from the CST. The nodes are those of D.
//! What the tree records is in `lua_record.rs`.
//!
//! A table is a `Type` without a name, its fields are `Pair`s, and a `Declared`
//! key is the name of a field. `require "a"` is an `Import` where it stands.

use super::d_tree::{Expr, Module, Node, Routine, Type};
use crate::lexer::lua_scan::{next, Raw, Sort};

/// The longest text that is kept: a module, a key.
const LONGEST: usize = 200;

pub(crate) fn is_name(text: &str) -> bool {
    !text.is_empty() && !text.starts_with(|ch: char| ch.is_ascii_digit()) && text.chars().all(|ch| ch == '_' || ch.is_alphanumeric())
}

/// What stands in the quotes or the long brackets, if it may name something.
pub(crate) fn text(raw: &[u8]) -> Node {
    let inner = match raw {
        [b'[', ..] => {
            let level = 1 + raw.iter().skip(1).take_while(|byte| **byte == b'=').count();
            raw.get(level + 1..raw.len().saturating_sub(level + 1))
        }
        _ => raw.get(1..raw.len().saturating_sub(1)),
    };
    let known = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.' | b'/') || *byte >= 0x80;
    match inner.filter(|inner| !inner.is_empty() && inner.len() <= LONGEST && inner.iter().all(known)) {
        Some(inner) => Node::Text(String::from_utf8_lossy(inner).into_owned()),
        None => Node::Constant,
    }
}

/// `callee(args)`
pub(crate) fn call(callee: Expr, mut args: Vec<Expr>, end: u32) -> Expr {
    let requires = matches!(&callee.node, Node::Name(name) if name == "require");
    match args.as_mut_slice() {
        [Expr { node: Node::Text(path), .. }] if requires => {
            let path = std::mem::take(path);
            Expr::new(Node::Import(vec![Module { path, ..Module::default() }]), callee.line, end)
        }
        _ => Expr::call(callee, args, end),
    }
}

/// `base[inner]`: `a["b"]` is `a.b`.
pub(crate) fn index(base: Expr, inner: Vec<Expr>, end: u32) -> Expr {
    match inner.as_slice() {
        [Expr { node: Node::Text(name), line, .. }] if is_name(name) => Expr::member(base, name.as_bytes(), *line),
        _ => {
            let line = base.line;
            Expr::new(Node::Index(Box::new(base), inner), line, end)
        }
    }
}

pub(crate) fn table(fields: Vec<Expr>) -> Node {
    Node::Type(Box::new(Type { name: None, bases: Vec::new(), body: fields }))
}

/// `[key] = value`
pub(crate) fn field(mut key: Vec<Expr>, value: Option<Expr>, line: u32, end: u32) -> Expr {
    let key = match key.pop() {
        Some(Expr { node: Node::Text(name), line, .. }) if is_name(&name) => Expr::declared(name.as_bytes(), line),
        key => key.unwrap_or_else(|| Expr::nothing(line, line)),
    };
    Expr::pair(key, value.unwrap_or_else(|| Expr::nothing(end, end)))
}

/// `function name(params) body end`. `word` is what it begins with; a name with
/// a dot is shown if what holds it is.
pub(crate) fn routine(word: &[u8], name: Option<&[u8]>, params: Vec<Expr>, body: Expr, line: u32, end: u32) -> Expr {
    let name = name.map(|name| {
        let (mut found, mut start) = (String::new(), 0);
        while start < name.len() {
            let Raw { sort, end, .. } = next(name, start);
            match sort {
                Sort::Word => found.push_str(&String::from_utf8_lossy(&name[start..end])),
                Sort::Operator => found.push('.'),
                _ => {}
            }
            start = end;
        }
        found
    });
    let shown = name.as_ref().is_some_and(|name| !name.contains('.')) && !word.starts_with(b"local");
    let routine = Routine { name, params, body: vec![body], silent: false };
    Expr { shown, ..Expr::new(Node::Routine(Box::new(routine)), line, end) }
}

/// `targets = values`. Each name that is declared gets its own value, the last
/// value gives all that it results in to the names that are left.
pub(crate) fn stored(targets: Vec<Expr>, values: Vec<Expr>, line: u32, end: u32) -> Expr {
    let declares = targets.iter().all(|target| matches!(target.node, Node::Declared(..)));
    let bind = |targets: Vec<Expr>, values: Vec<Expr>| {
        let target = Expr::list(targets, false, line, line);
        let value = Expr::list(values, false, line, end);
        Expr::new(Node::Assign(Box::new(target), Box::new(value), false), line, end)
    };
    if targets.is_empty() || values.is_empty() && !declares {
        return Expr::list(targets.into_iter().chain(values).collect(), true, line, end);
    }
    if !declares || values.len() < 2 {
        return bind(targets, values);
    }
    let pairs = (targets.len().min(values.len())).saturating_sub(1);
    let mut items = Vec::with_capacity(pairs + 1);
    let mut t_iter = targets.into_iter();
    let mut v_iter = values.into_iter();
    for _ in 0..pairs {
        items.push(bind(vec![t_iter.next().unwrap()], vec![v_iter.next().unwrap()]));
    }
    items.push(bind(t_iter.collect(), v_iter.collect()));
    Expr::body(items, line, end)
}
