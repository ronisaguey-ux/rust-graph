//! What both readers of Zig make of its shapes: `src/parser/zig.rs` from tokens
//! and `src/deep_facts/zig.rs` from the CST.

use super::d_tree::{self, Expr, Module, Node, Routine, Type};

fn text(name: &[u8]) -> String {
    let name = name.strip_prefix(b"@\"").and_then(|name| name.strip_suffix(b"\"")).unwrap_or(name);
    String::from_utf8_lossy(name).into_owned()
}

/// `u8`, `i32`, `f64`, `usize`, `void`: a type that is part of the language.
fn is_primitive(word: &[u8]) -> bool {
    match word {
        b"_" | b"anyerror" | b"anyopaque" | b"bool" | b"isize" | b"noreturn" | b"type" | b"usize" | b"void" => true,
        b"c_char" | b"c_short" | b"c_ushort" | b"c_int" | b"c_uint" | b"c_long" | b"c_ulong" | b"c_longlong" | b"c_ulonglong"
        | b"c_longdouble" | b"comptime_int" | b"comptime_float" => true,
        [b'u' | b'i' | b'f', size @ ..] => !size.is_empty() && size.iter().all(u8::is_ascii_digit),
        _ => false,
    }
}

/// `Self` is what a type calls itself by custom.
pub(crate) fn name(word: &[u8]) -> Node {
    match word {
        b"Self" => Node::Name("self".to_string()),
        _ if is_primitive(word) => Node::Constant,
        _ => d_tree::name(text(word).as_bytes()),
    }
}

/// `.name`: something of the type that is expected where it stands.
pub(crate) fn literal(name: &[u8], line: u32) -> Expr {
    Expr::new(Node::Member(Box::new(Expr::nothing(line, line)), text(name), line), line, line)
}

/// The name of the type `of`: `A` for `A`, `!A` and `A(u8)`.
fn type_name(of: &Expr) -> Option<String> {
    match &of.node {
        Node::Call(callee, _) => type_name(callee),
        Node::Merge(items) => type_name(items.last()?),
        _ => of.path(),
    }
}

/// `A.init(b)` for the `.init(b)` that `value` may result in, where an `of` is
/// expected.
fn expected(value: Expr, of: Option<&str>) -> Expr {
    let Some(name) = of else { return value };
    let Expr { node, line, end, .. } = value;
    let inner = |value: Expr| expected(value, of);
    let node = match node {
        Node::Call(callee, args) => Node::Call(Box::new(inner(*callee)), args),
        Node::Member(base, field, at) if matches!(base.node, Node::Constant) => {
            Node::Member(Box::new(Expr::new(Node::Name(name.to_string()), line, line)), field, at)
        }
        Node::Branch(arms) => Node::Branch(arms.into_iter().map(|(test, arm)| (test, inner(arm))).collect()),
        Node::Merge(items) => Node::Merge(items.into_iter().map(inner).collect()),
        Node::Case(items) => Node::Case(items.into_iter().map(inner).collect()),
        Node::Pair(binds, arm) => Node::Pair(binds, Box::new(inner(*arm))),
        Node::Return(Some(value)) => Node::Return(Some(Box::new(inner(*value)))),
        node => node,
    };
    Expr { node, line, end, ..value }
}

/// `name: of`, `const name`
pub(crate) fn declared(name: &[u8], of: Option<Expr>, line: u32) -> Expr {
    if name == b"_" {
        return Expr::nothing(line, line);
    }
    Expr::new(Node::Declared(of.map(Box::new), text(name)), line, line)
}

/// A parameter keeps its place, even if nothing can read it.
pub(crate) fn param(name: &[u8], of: Expr, line: u32) -> Expr {
    Expr::new(Node::Declared(Some(Box::new(of)), text(name)), line, line)
}

/// What runs where `items` stand, though they name nothing there: the type a
/// function results in, the one behind a field.
pub(crate) fn aside(items: Vec<Expr>, line: u32) -> Expr {
    let end = items.last().map_or(line, |last| last.end);
    Expr::new(Node::Index(Box::new(Expr::nothing(line, line)), items), line, end)
}

/// `[sizes]of`
pub(crate) fn array(of: Expr, sizes: Vec<Expr>, line: u32, end: u32) -> Expr {
    Expr::new(Node::Index(Box::new(of), sizes), line, end)
}

/// `of{ items }`
pub(crate) fn made(of: Expr, items: Vec<Expr>, end: u32) -> Expr {
    let line = of.line;
    let node = match of.node {
        Node::Constant => Node::Merge(items),
        Node::Index(of, mut sizes) => {
            sizes.push(*of);
            Node::Index(Box::new(Expr::new(Node::Merge(items), line, end)), sizes)
        }
        _ => Node::Call(Box::new(of), items),
    };
    Expr::new(node, line, end)
}

/// `callee(args)`, and `@name(args)` with the `@` in the name of the callee.
pub(crate) fn call(callee: Expr, args: Vec<Expr>, path: Option<&[u8]>, end: u32) -> Expr {
    let line = callee.line;
    let node = match (&callee.node, path) {
        (Node::Name(name), _) if name == "@This" => Node::Name("self".to_string()),
        (Node::Name(name), Some(path)) if name == "@import" => Node::Import(vec![module(path)]),
        _ => return Expr::call(callee, args, end),
    };
    Expr::new(node, line, end)
}

/// The text of the string literal `literal`.
pub(crate) fn quoted(literal: &[u8]) -> Option<&[u8]> {
    literal.strip_prefix(b"\"")?.strip_suffix(b"\"")
}

/// A path to a file starts at the file it is written in; any other name is one
/// of the build.
fn module(path: &[u8]) -> Module {
    let path = text(path);
    let near = path.ends_with(".zig") && !path.starts_with("./") && !path.starts_with("../");
    Module { path: if near { format!("./{path}") } else { path }, ..Module::default() }
}

/// `@import("a").b.c`: the module, and what is taken from it.
fn imported(value: &Expr) -> Option<Module> {
    match &value.node {
        Node::Import(modules) => modules.first().cloned(),
        Node::Member(base, field, _) => {
            let mut found = imported(base)?;
            if !found.name.is_empty() {
                found.name.push('.');
            }
            found.name.push_str(field);
            Some(found)
        }
        _ => None,
    }
}

/// `usingnamespace value`
pub(crate) fn opened(value: Expr, line: u32, end: u32) -> Expr {
    match imported(&value) {
        Some(module) => Expr::new(Node::Import(vec![Module { open: true, ..module }]), line, end),
        None => value,
    }
}

/// Gives the types without a name that `value` may result in the name `name`.
fn called(value: Expr, name: &str) -> Expr {
    let Expr { node, line, end, .. } = value;
    let inner = |value: Expr| called(value, name);
    let node = match node {
        Node::Type(of) if of.name.is_none() => Node::Type(Box::new(Type { name: Some(name.to_string()), ..*of })),
        Node::Branch(arms) => Node::Branch(arms.into_iter().map(|(test, arm)| (test, inner(arm))).collect()),
        Node::Merge(items) => Node::Merge(items.into_iter().map(inner).collect()),
        Node::Body(items) => Node::Body(items.into_iter().map(inner).collect()),
        Node::Case(items) => Node::Case(items.into_iter().map(inner).collect()),
        Node::Pair(binds, arm) => Node::Pair(binds, Box::new(inner(*arm))),
        Node::Return(Some(value)) => Node::Return(Some(Box::new(inner(*value)))),
        node => node,
    };
    Expr { node, line, end, ..value }
}

/// `const targets = value`
pub(crate) fn bound(mut targets: Vec<Expr>, value: Option<Expr>, shown: bool, line: u32, end: u32) -> Expr {
    let single = targets.len() == 1;
    let target = if single { targets.remove(0) } else { Expr::new(Node::Merge(targets), line, line) };
    let Some(value) = value else { return Expr { line, end, shown, ..target } };
    let Node::Declared(of, name) = &target.node else { return stored(target, value, line, end) };
    if let Some(module) = imported(&value) {
        let module = Module { alias: name.clone(), shown, ..module };
        return Expr::new(Node::Import(vec![module]), line, end);
    }
    // `const Self = @This();`
    if matches!(&value.node, Node::Name(own) if own == "self") {
        return declared(name.as_bytes(), Some(value), line);
    }
    let value = expected(called(value, name), of.as_deref().and_then(type_name).as_deref());
    match value.node {
        Node::Type(_) => Expr { line, end, shown, ..value },
        _ => stored(target, value, line, end),
    }
}

/// `target = value`
pub(crate) fn stored(target: Expr, value: Expr, line: u32, end: u32) -> Expr {
    Expr::new(Node::Assign(Box::new(target), Box::new(value), false), line, end)
}

/// `|a, *b|` over `from`, a value for each name.
pub(crate) fn captured(names: &[(&[u8], u32)], from: Vec<Expr>, line: u32) -> Expr {
    let end = names.last().map_or(line, |(_, line)| *line);
    let declare = |(name, line): &(&[u8], u32)| declared(name, None, *line);
    if from.len() != names.len() {
        let names = Expr::new(Node::Merge(names.iter().map(declare).collect()), line, end);
        return stored(names, Expr::new(Node::Merge(from), line, end), line, end);
    }
    let pairs = names.iter().zip(from).map(|(name, from)| stored(declare(name), from, line, end));
    Expr::body(pairs.collect(), line, end)
}

/// What stands behind `|a|` and reads it.
pub(crate) fn within(binds: Option<Expr>, arm: Expr) -> Expr {
    match binds {
        Some(binds) => Expr::pair(binds, arm),
        None => arm,
    }
}

/// The value that `expr` has again where it is named: `a.b` for `a.b`.
pub(crate) fn again(expr: &Expr) -> Expr {
    let node = expr.path().map_or(Node::Constant, Node::Name);
    Expr::new(node, expr.line, expr.end)
}

/// True for a value that is there without a block, a jump or a store.
pub(crate) fn is_plain(expr: &Expr) -> bool {
    match &expr.node {
        Node::Assign(..) | Node::Return(_) | Node::Case(_) | Node::Body(_) | Node::While(..) | Node::Try(_) => false,
        Node::Routine(_) | Node::Type(_) | Node::Import(_) => false,
        node => {
            let mut plain = true;
            node.each(&mut |inner| plain = plain && is_plain(inner));
            plain
        }
    }
}

/// `left orelse right`, `left catch right`
pub(crate) fn fallback(left: Expr, right: Expr) -> Expr {
    if is_plain(&right) {
        return Expr::infix(left, right);
    }
    let (line, end) = (right.line, right.end);
    Expr::infix(left, Expr::new(Node::Branch(vec![(None, right)]), line, end))
}

/// `if (test) |a| arm else |b| other`
pub(crate) fn choice(arms: Vec<(Option<Expr>, Expr)>, line: u32, end: u32) -> Expr {
    Expr::new(Node::Branch(arms), line, end)
}

/// `while (test) : (step) body else other`, and `for`, whose names are bound in
/// `first`.
pub(crate) struct Loop {
    pub first: Option<Expr>,
    pub test: Expr,
    pub step: Vec<Expr>,
    pub body: Expr,
    pub other: Option<Expr>,
}

impl Loop {
    pub(crate) fn build(self, line: u32, end: u32) -> Expr {
        let last = self.body.end;
        let body = if self.step.is_empty() { self.body } else { Expr::body(std::iter::once(self.body).chain(self.step).collect(), line, last) };
        let turn = Expr::new(Node::While(Box::new(self.test), Box::new(body)), line, last);
        let items: Vec<Expr> = self.first.into_iter().chain([turn]).chain(self.other.map(handed)).collect();
        Expr::list(items, true, line, end)
    }
}

/// A value that a loop or a block results in: `break value`.
pub(crate) fn handed(value: Expr) -> Expr {
    match value.node {
        Node::Body(_) | Node::Pair(..) => value,
        _ => {
            let (line, end) = (value.line, value.end);
            Expr::new(Node::Case(vec![value]), line, end)
        }
    }
}

/// An arm of a `switch`: its values, or none for `else`, the names it binds and
/// what it does.
pub(crate) struct Arm<'a> {
    pub values: Vec<Expr>,
    pub names: Vec<(&'a [u8], u32)>,
    pub body: Expr,
    pub line: u32,
}

/// `switch (of) { arms }`
pub(crate) fn switched(of: Expr, arms: Vec<Arm>, line: u32, end: u32) -> Expr {
    let from = again(&of);
    let mut of = Some(of);
    let arms = arms.into_iter().map(|arm| {
        let test: Vec<Expr> = of.take().into_iter().chain(arm.values).collect();
        let test = (!test.is_empty()).then(|| Expr::new(Node::Merge(test), arm.line, arm.line));
        let binds = (!arm.names.is_empty()).then(|| captured(&arm.names, vec![again(&from)], arm.line));
        (test, within(binds, arm.body))
    });
    let arms: Vec<(Option<Expr>, Expr)> = arms.collect();
    match of {
        Some(of) => of,
        None => Expr::new(Node::Branch(arms), line, end),
    }
}

/// `struct { body }`. `given` stands in the brackets before it.
pub(crate) fn contained(given: Vec<Expr>, body: Vec<Expr>, line: u32, end: u32) -> Expr {
    let given = (!given.is_empty()).then(|| aside(given, line));
    let of = Type { name: None, bases: Vec::new(), body: given.into_iter().chain(body).collect() };
    Expr::new(Node::Type(Box::new(of)), line, end)
}

/// `name: of = value,` in a type.
pub(crate) fn field(name: &[u8], of: Option<Expr>, value: Option<Expr>, line: u32, end: u32) -> Expr {
    bound(vec![declared(name, of, line)], value, false, line, end)
}

/// `name = value,` in an `enum`, and a type without a name in a tuple.
pub(crate) fn entry(of: Expr, value: Option<Expr>, line: u32) -> Expr {
    match (of.node, value) {
        (Node::Assign(_, value, _), _) => *value,
        (_, Some(value)) => value,
        (node, None) => aside(vec![Expr { node, ..of }], line),
    }
}

/// The parts of a function before its body.
#[derive(Default)]
pub(crate) struct Signature {
    pub params: Vec<Expr>,
    /// The type it results in.
    pub result: Option<Expr>,
}

/// `fn name(params) result { body }`. A type that it returns without a name is
/// known by the name of the function.
pub(crate) fn routine(name: &[u8], of: Signature, body: Option<Expr>, shown: bool, line: u32, end: u32) -> Expr {
    let name = text(name);
    let makes = of.result.as_ref().and_then(type_name);
    let result = of.result.map(|result| aside(vec![result], line));
    let body = body.map(|body| returned(body, &name, makes.as_deref()));
    let of = Routine { name: Some(name), params: of.params, body: result.into_iter().chain(body).collect(), silent: false };
    Expr { shown, ..Expr::new(Node::Routine(Box::new(of)), line, end) }
}

/// Names the types that the `return`s among the statements of `body` hand on.
fn returned(body: Expr, name: &str, of: Option<&str>) -> Expr {
    let Expr { node, line, end, .. } = body;
    let node = match node {
        Node::Return(_) => return expected(called(Expr { node, line, end, ..body }, name), of),
        Node::Body(items) => Node::Body(items.into_iter().map(|item| returned(item, name, of)).collect()),
        Node::Branch(arms) => Node::Branch(arms.into_iter().map(|(test, arm)| (test, returned(arm, name, of))).collect()),
        node => node,
    };
    Expr { node, line, end, ..body }
}

/// `test "name" { body }`. No other function can have its name.
pub(crate) fn tested(name: &[u8], body: Expr, line: u32, end: u32) -> Expr {
    let name = match quoted(name).unwrap_or(name) {
        b"" => format!("<anonymous>@{line}"),
        name => format!("test {}", text(name)),
    };
    let of = Routine { name: Some(name), params: Vec::new(), body: vec![body], silent: true };
    Expr::new(Node::Routine(Box::new(of)), line, end)
}

/// `a, const b = value`: the last item holds the value.
pub(crate) fn listed(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    match items.pop() {
        Some(Expr { node: Node::Assign(last, value, reads), .. }) if !items.is_empty() => {
            items.push(*last);
            let targets = Expr::new(Node::Merge(items), line, end);
            Expr::new(Node::Assign(Box::new(targets), value, reads), line, end)
        }
        last => Expr::list(items.into_iter().chain(last).collect(), true, line, end),
    }
}
