//! What both OCaml readers make of a file, and how the pieces of a chain become
//! values. Each reader finds the pieces on its own; which operator holds more
//! tightly, what a name calls and what a pattern binds is decided here.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A value that names nothing: a number, a text, a bare constructor.
    Constant,
    /// `()`
    Unit,
    /// `x`, `M.x`, `x.size`
    Name(String),
    /// `(f x).size`
    Field(Box<Expr>, String),
    /// `a.(i)`
    Index(Box<Expr>, Box<Expr>),
    /// `o#run`
    Method(Box<Expr>, String),
    /// `new M.c`
    New(String),
    Apply(Box<Expr>, Vec<Arg>),
    /// Values side by side: `(a, b)`, `[a; b]`, `a + b`, `Some a`.
    Group(Vec<Expr>),
    /// `a.x <- b`, `a := b`
    Assign(Box<Expr>, Box<Expr>),
    /// `a; b`, `let x = a in b`: the last one is the value.
    Block(Vec<Expr>),
    Fun(Vec<Pattern>, Box<Expr>),
    /// `function A -> 1 | B -> 2`
    Function(Vec<Arm>),
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    Match(Box<Expr>, Vec<Arm>),
    Try(Box<Expr>, Vec<Arm>),
    While(Box<Expr>, Box<Expr>),
    /// The variable, where it starts and ends, and what is done with it.
    For(Pattern, Box<Expr>, Box<Expr>),
    /// `object (self) ... end`
    Object(Option<String>, Vec<Expr>),
    /// The lines of `struct ... end` that no name stands for.
    Structure(Vec<Expr>),

    // What stands in a structure, and after a `let` in a block.
    Let(Vec<Binding>),
    Module(Box<Module>),
    /// `open M`, and `include M`, which hands on all of it.
    Open(String, bool),
    Class(Box<Class>),
    /// `external f : t = "f"`
    External(String),
    /// `val f : t`, `method virtual run : t`
    Declared(String),
    /// `method run x = ...`
    Action(Box<Binding>),
    /// `val mutable size = 0`
    Attribute(Box<Binding>),
    Inherit(Box<Expr>),
}

pub(crate) struct Arg {
    /// The `f` of `~f:x`.
    pub name: Option<String>,
    pub value: Expr,
}

pub(crate) struct Arm {
    pub pattern: Pattern,
    pub test: Option<Expr>,
    pub value: Expr,
}

#[derive(Default)]
pub(crate) struct Pattern {
    /// The `f` of `~f` and `?f:g`.
    pub label: Option<String>,
    /// The variables it binds, in order.
    pub names: Vec<String>,
    /// The first name stands for the whole value.
    pub whole: bool,
    /// `()`
    pub unit: bool,
    /// The `0` of `?(limit = 0)`.
    pub default: Option<Box<Expr>>,
    pub line: u32,
}

/// `f x y = value`, `a, b = value`
pub(crate) struct Binding {
    /// The function or the one variable that is bound.
    pub name: Option<String>,
    pub params: Vec<Pattern>,
    pub pattern: Pattern,
    pub value: Option<Expr>,
    pub line: u32,
    pub end: u32,
}

pub(crate) struct Module {
    pub name: String,
    /// `module type`
    pub kind: bool,
    pub shape: Shape,
}

/// What a module expression says.
#[derive(Default)]
pub(crate) struct Shape {
    pub items: Vec<Expr>,
    /// The module it names: the `N` of `N`, the `F` of `F (X)`.
    pub path: Option<String>,
    /// It is what a functor makes.
    pub applied: bool,
    /// The modules without a name and the values that the functor is given.
    pub given: Vec<Expr>,
}

impl Shape {
    /// `(X)`, `(struct ... end)`, `(val e)` after a functor.
    pub(crate) fn give(&mut self, given: Shape, line: u32, end: u32) {
        self.applied = true;
        self.given.extend(given.given);
        if !given.items.is_empty() {
            let module = Module { name: format!("<anonymous>@{line}"), kind: false, shape: Shape { items: given.items, ..Shape::default() } };
            self.given.push(Expr::new(Node::Module(Box::new(module)), line, end));
        }
    }
}

pub(crate) struct Class {
    pub name: String,
    pub params: Vec<Pattern>,
    pub body: Expr,
}

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32, end: u32) -> Expr {
        let mut below = 0;
        node.each(&mut |expr| below = below.max(expr.height));
        match below >= MAX_DEPTH {
            true => Expr { node: Node::Constant, line, end, height: 1 },
            false => Expr { node, line, end, height: below + 1 },
        }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    /// `x`, `x.size`: the path of a value that can be assigned.
    pub(crate) fn path(&self) -> Option<&str> {
        match &self.node {
            Node::Name(name) => Some(name),
            Node::Index(base, _) | Node::Field(base, _) => base.path(),
            _ => None,
        }
    }
}

impl Pattern {
    /// `A x | B x` binds one variable.
    pub(crate) fn bind(&mut self, names: impl IntoIterator<Item = String>) {
        for name in names {
            if !self.names.contains(&name) {
                self.names.push(name);
            }
        }
    }
}

impl Node {
    /// Calls `see` with each expression right below this one.
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        let pattern = |pattern: &Pattern, see: &mut dyn FnMut(&Expr)| pattern.default.iter().for_each(|value| see(value));
        let arms = |arms: &[Arm], see: &mut dyn FnMut(&Expr)| {
            for arm in arms {
                pattern(&arm.pattern, see);
                arm.test.iter().for_each(&mut *see);
                see(&arm.value);
            }
        };
        let binding = |binding: &Binding, see: &mut dyn FnMut(&Expr)| {
            binding.params.iter().for_each(|param| pattern(param, see));
            binding.value.iter().for_each(see);
        };
        match self {
            Node::Constant | Node::Unit | Node::Name(_) | Node::New(_) => {}
            Node::Open(..) | Node::External(_) | Node::Declared(_) => {}
            Node::Field(base, _) | Node::Method(base, _) | Node::Inherit(base) => see(base),
            Node::Index(left, right) | Node::Assign(left, right) | Node::While(left, right) | Node::For(_, left, right) => {
                see(left);
                see(right);
            }
            Node::Apply(head, args) => {
                see(head);
                args.iter().for_each(|arg| see(&arg.value));
            }
            Node::Group(items) | Node::Block(items) | Node::Object(_, items) | Node::Structure(items) => items.iter().for_each(see),
            Node::Fun(params, body) => {
                params.iter().for_each(|param| pattern(param, see));
                see(body);
            }
            Node::Function(list) => arms(list, see),
            Node::Match(value, list) | Node::Try(value, list) => {
                see(value);
                arms(list, see);
            }
            Node::If(test, then, other) => {
                see(test);
                see(then);
                other.iter().for_each(|other| see(other));
            }
            Node::Let(bindings) => bindings.iter().for_each(|item| binding(item, see)),
            Node::Action(item) | Node::Attribute(item) => binding(item, see),
            Node::Module(module) => module.shape.given.iter().chain(&module.shape.items).for_each(see),
            Node::Class(class) => {
                class.params.iter().for_each(|param| pattern(param, see));
                see(&class.body);
            }
        }
    }
}

/// A piece of a chain, between two `;`.
pub(crate) enum Piece {
    /// A name with a small letter, or an operator in brackets: `( + )`.
    Word(String),
    Upper(String),
    Dot,
    /// `#`, and the `##` of JavaScript objects.
    Hash,
    /// `~` or `?` before a name.
    Mark,
    /// `~f:`, `?f:`
    Label(String),
    New,
    /// `!`, `lazy`, `assert`: the value goes through them.
    Sign,
    Operator(String),
    Value(Expr),
}

pub(crate) struct Part {
    pub piece: Piece,
    pub line: u32,
    pub end: u32,
}

/// Whether an operator hands one side on to the other.
#[derive(PartialEq)]
enum Way {
    /// `x |> f`, `x >>= f`
    Right,
    /// `f @@ x`, `f <$> x`
    Left,
    /// It combines two values.
    Plain,
    /// A function of the program.
    Called,
}

fn way(operator: &str) -> Way {
    match operator {
        "|>" | "<&>" => Way::Right,
        "@@" | "<$>" | "<*>" | "<|" | "=<<" => Way::Left,
        ">>" | ">>>" => Way::Called,
        _ if operator.starts_with(">>") || operator.starts_with(">|") => Way::Right,
        // The dots of a path are all that finds a function.
        _ if operator.contains('.') || operator.starts_with(char::is_alphabetic) => Way::Plain,
        "=" | "<>" | "<" | ">" | "<=" | ">=" | "==" | "!=" | "@" | "^" | "::" | "+" | "-" | "*" | "/" | "%" | "**" | "&&" | "||" | "&"
        | "," | ":=" | "<-" => Way::Plain,
        _ => Way::Called,
    }
}

fn is_test(operator: &str) -> bool {
    matches!(operator, "||" | "or" | "&&" | "&")
}

fn is_comparison(operator: &str) -> bool {
    !is_test(operator) && (operator.starts_with(['=', '<', '>', '|', '&', '$']) || operator == "!=")
}

fn is_concatenation(operator: &str) -> bool {
    operator.starts_with(['@', '^'])
}

/// The value of the pieces of a chain, which are the whole of it.
pub(crate) fn chain(parts: Vec<Part>, line: u32) -> Expr {
    let end = parts.last().map_or(line, |part| part.end);
    let line = parts.first().map_or(line, |part| part.line);
    let mut has_op = false;
    let mut assign_at = None;
    for (i, part) in parts.iter().enumerate() {
        if let Piece::Operator(name) = &part.piece {
            has_op = true;
            if assign_at.is_none() && (name == ":=" || name == "<-") {
                assign_at = Some(i);
                break;
            }
        }
    }
    if let Some(at) = assign_at {
        let mut left = parts;
        let right = left.split_off(at + 1);
        left.pop();
        let (left, right) = (side(left, line), chain(right, line));
        return Expr::new(Node::Assign(Box::new(left), Box::new(right)), line, end);
    }
    if !has_op {
        return applied(parts, line);
    }
    side(parts, line)
}

/// A field of a record: `x = value`, `x`.
pub(crate) fn field(mut parts: Vec<Part>, line: u32) -> Expr {
    if let Some(at) = parts.iter().position(|part| matches!(&part.piece, Piece::Operator(name) if name == "=")) {
        parts.drain(..=at);
    }
    chain(parts, line)
}

fn has_matching_op(parts: &[Part], pred: impl Fn(&str) -> bool) -> bool {
    parts.iter().any(|part| matches!(&part.piece, Piece::Operator(name) if pred(name)))
}

/// A chain that assigns nothing.
fn side(parts: Vec<Part>, line: u32) -> Expr {
    if !has_matching_op(&parts, |name| name == ",") {
        return tested(parts, line);
    }
    let (items, _) = split(parts, |name| name == ",");
    group(items.into_iter().map(|item| tested(item, line)).collect(), line)
}

fn tested(parts: Vec<Part>, line: u32) -> Expr {
    if !has_matching_op(&parts, is_test) {
        return compared(parts, line);
    }
    let (tests, _) = split(parts, is_test);
    group(tests.into_iter().map(|test| compared(test, line)).collect(), line)
}

/// Values side by side. One alone is that value.
pub(crate) fn group(mut items: Vec<Expr>, line: u32) -> Expr {
    if items.len() == 1 {
        return items.pop().unwrap();
    }
    let (first, end) = (items.first().map_or(line, |item| item.line), items.last().map_or(line, |item| item.end));
    Expr::new(Node::Group(items), first, end)
}

fn compared(parts: Vec<Part>, line: u32) -> Expr {
    if !has_matching_op(&parts, is_comparison) {
        return concatenated(parts, line);
    }
    let (items, operators) = split(parts, is_comparison);
    combine(items.into_iter().map(|item| concatenated(item, line)).collect(), operators, line)
}

/// `f @@ g @@ x` starts at its end.
fn concatenated(parts: Vec<Part>, line: u32) -> Expr {
    if !has_matching_op(&parts, is_concatenation) {
        return calculated(parts, line);
    }
    let (items, operators) = split(parts, is_concatenation);
    let mut items: Vec<Expr> = items.into_iter().map(|item| calculated(item, line)).collect();
    if operators.iter().all(|by| way(&by.0) == Way::Plain) {
        return group(items, line);
    }
    let mut last = items.pop().unwrap_or_else(|| Expr::nothing(line, line));
    for (item, by) in items.into_iter().rev().zip(operators.into_iter().rev()) {
        last = joined(item, by, last);
    }
    last
}

fn calculated(parts: Vec<Part>, line: u32) -> Expr {
    if !has_matching_op(&parts, |_| true) {
        return applied(parts, line);
    }
    let (items, operators) = split(parts, |_| true);
    combine(items.into_iter().map(|item| applied(item, line)).collect(), operators, line)
}

fn combine(items: Vec<Expr>, operators: Vec<(String, u32)>, line: u32) -> Expr {
    if operators.iter().all(|by| way(&by.0) == Way::Plain) {
        return group(items, line);
    }
    let mut items = items.into_iter();
    let first = items.next().unwrap_or_else(|| Expr::nothing(line, line));
    items.zip(operators).fold(first, |left, (right, by)| joined(left, by, right))
}

fn joined(left: Expr, (operator, line): (String, u32), right: Expr) -> Expr {
    match way(&operator) {
        Way::Right => handed(right, left),
        Way::Left => handed(left, right),
        Way::Plain => group(vec![left, right], line),
        Way::Called => {
            let (first, end) = (left.line, right.end);
            let args = [left, right].map(|value| Arg { name: None, value }).into();
            Expr::new(Node::Apply(Box::new(Expr::new(Node::Name(operator), line, line)), args), first, end)
        }
    }
}

/// `f x`, where `f` may already have been given something.
fn handed(function: Expr, value: Expr) -> Expr {
    given(function, vec![Arg { name: None, value }])
}

fn given(function: Expr, args: Vec<Arg>) -> Expr {
    let (line, end) = (function.line, function.end.max(args.last().map_or(0, |arg| arg.value.end)));
    match function.node {
        _ if args.is_empty() => function,
        // A constructor keeps what it is given.
        Node::Constant => group(args.into_iter().map(|arg| arg.value).collect(), line),
        Node::Apply(head, mut before) => {
            before.extend(args);
            Expr::new(Node::Apply(head, before), line, end)
        }
        _ => Expr::new(Node::Apply(Box::new(function), args), line, end),
    }
}

/// The parts between the operators that `splits` holds for, and those with their
/// lines. A sign with nothing before it (`-1`) splits nothing.
fn split(parts: Vec<Part>, splits: impl Fn(&str) -> bool) -> (Vec<Vec<Part>>, Vec<(String, u32)>) {
    let (mut out, mut operators, mut last) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        match part.piece {
            Piece::Operator(name) if splits(&name) => {
                if !last.is_empty() {
                    out.push(std::mem::take(&mut last));
                    operators.push((name, part.line));
                }
            }
            _ => last.push(part),
        }
    }
    if last.is_empty() {
        operators.pop();
    } else {
        out.push(last);
    }
    (out, operators)
}

/// `f x ~y:z`
fn applied(parts: Vec<Part>, line: u32) -> Expr {
    let mut parts = parts.into_iter().peekable();
    let mut head: Option<Expr> = None;
    let mut args: Vec<Arg> = Vec::new();
    while let Some(part) = parts.next() {
        let (piece, name) = match part.piece {
            Piece::Label(name) => match parts.next() {
                Some(next) => (next, Some(name)),
                None => break,
            },
            Piece::Mark => match parts.next() {
                Some(Part { piece: Piece::Word(name), line, end }) => {
                    let value = Expr::new(Node::Name(name.clone()), line, end);
                    if head.is_none() {
                        head = Some(value);
                    } else {
                        args.push(Arg { name: Some(name), value });
                    }
                    continue;
                }
                Some(next) => (next, None),
                None => break,
            },
            Piece::Sign => continue,
            _ => (part, None),
        };
        if let Some(value) = simple(piece, &mut parts) {
            if head.is_none() {
                head = Some(value);
            } else {
                args.push(Arg { name, value });
            }
        }
    }
    match head {
        None => Expr::nothing(line, line),
        Some(head) if args.is_empty() => head,
        Some(head) => given(head, args),
    }
}

/// A value with the fields, the methods and the brackets after it.
fn simple(first: Part, parts: &mut std::iter::Peekable<std::vec::IntoIter<Part>>) -> Option<Expr> {
    let (line, mut end) = (first.line, first.end);
    let mut node = match first.piece {
        Piece::Word(name) => Node::Name(name),
        Piece::Upper(name) => return Some(path(name, line, end, parts)),
        Piece::Value(value) => return Some(after(value, parts)),
        Piece::New => {
            let mut name = String::new();
            while let Some(part) = parts.next_if(|part| matches!(part.piece, Piece::Word(_) | Piece::Upper(_) | Piece::Dot)) {
                end = part.end;
                match part.piece {
                    Piece::Upper(module) => name.push_str(&module),
                    Piece::Dot => name.push('.'),
                    Piece::Word(class) => {
                        name.push_str(&class);
                        break;
                    }
                    _ => {}
                }
            }
            Node::New(name)
        }
        // A prefix operator holds what follows.
        Piece::Sign => {
            let next = parts.next()?;
            return simple(next, parts);
        }
        _ => return None,
    };
    if matches!(&node, Node::New(name) if name.is_empty()) {
        node = Node::Constant;
    }
    Some(after(Expr::new(node, line, end), parts))
}

/// `M.x`, `M.N.(...)`, `M.Some`
fn path(first: String, line: u32, mut end: u32, parts: &mut std::iter::Peekable<std::vec::IntoIter<Part>>) -> Expr {
    let mut name = first;
    while parts.next_if(|part| matches!(part.piece, Piece::Dot)).is_some() {
        let Some(next) = parts.next() else { break };
        end = next.end;
        match next.piece {
            Piece::Upper(module) => {
                name.push('.');
                name.push_str(&module);
            }
            Piece::Word(word) => {
                name.push('.');
                name.push_str(&word);
                return after(Expr::new(Node::Name(name), line, end), parts);
            }
            // `M.(f x)`: what stands in the brackets.
            Piece::Value(value) => return after(value, parts),
            _ => break,
        }
    }
    Expr::nothing(line, end)
}

/// The value with what follows it: `.size`, `.(i)`, `#run`.
fn after(mut value: Expr, parts: &mut std::iter::Peekable<std::vec::IntoIter<Part>>) -> Expr {
    while let Some(by) = parts.next_if(|part| matches!(part.piece, Piece::Dot | Piece::Hash)) {
        let Some(next) = parts.next() else { break };
        let (line, end) = (value.line, next.end);
        let node = match (by.piece, next.piece) {
            (Piece::Dot, Piece::Word(field)) => match value.node {
                Node::Name(name) => Node::Name(format!("{name}.{field}")),
                _ => Node::Field(Box::new(value), field),
            },
            (Piece::Dot, Piece::Value(index)) => Node::Index(Box::new(value), Box::new(index)),
            (Piece::Hash, Piece::Word(method)) => Node::Method(Box::new(value), method),
            // `x.M.size` names the field `size`.
            _ => continue,
        };
        value = Expr::new(node, line, end);
    }
    value
}

/// A piece of a pattern.
pub(crate) enum Mould {
    /// A variable, or an operator in brackets.
    Word(String),
    Upper,
    Dot,
    /// `#`: what follows names a type.
    Hash,
    Mark,
    Label(String),
    /// `,`, `|`, `::`, `..`, `-`, `lazy`, `exception`
    Joint,
    As,
    Constant,
    Inner(Pattern),
}

pub(crate) struct Bit {
    pub mould: Mould,
    pub line: u32,
}

/// The pattern that all of `bits` make.
pub(crate) fn pattern(bits: Vec<Bit>, line: u32) -> Pattern {
    let line = bits.first().map_or(line, |bit| bit.line);
    if let [_] | [_, _] = bits[..] {
        let single = matches!(&bits[0].mould, Mould::Word(_) | Mould::Inner(_)) && bits.len() == 1;
        if single || matches!(&bits[0].mould, Mould::Mark | Mould::Label(_)) {
            return params(bits).into_iter().next().unwrap_or_default();
        }
    }
    let mut out = Pattern { line, ..Pattern::default() };
    let (mut hash, mut alias) = (false, false);
    for bit in bits {
        let typed = std::mem::replace(&mut hash, matches!(bit.mould, Mould::Hash));
        match bit.mould {
            Mould::Word(_) if typed => {}
            Mould::Word(name) if alias => {
                out.names.insert(0, name);
                out.whole = true;
                alias = false;
            }
            Mould::Word(name) => out.bind([name]),
            Mould::Inner(inner) => out.bind(inner.names),
            Mould::As => alias = true,
            _ => {}
        }
    }
    out
}

/// The patterns side by side: `x (a, b) ~f ?(limit = 3)`.
pub(crate) fn params(bits: Vec<Bit>) -> Vec<Pattern> {
    let mut out: Vec<Pattern> = Vec::new();
    let (mut label, mut marked, mut dot) = (None, false, false);
    for bit in bits {
        let follows = std::mem::take(&mut dot);
        let line = bit.line;
        let mut made = match bit.mould {
            Mould::Word(name) => Pattern { names: vec![name], whole: true, line, ..Pattern::default() },
            Mould::Inner(inner) => {
                if follows {
                    // `M.(p)`
                    out.pop();
                }
                Pattern { line, ..inner }
            }
            Mould::Upper if follows => continue,
            Mould::Upper | Mould::Constant => Pattern { line, ..Pattern::default() },
            Mould::Dot => {
                dot = true;
                continue;
            }
            Mould::Mark => {
                marked = true;
                continue;
            }
            Mould::Label(name) => {
                label = Some(name);
                continue;
            }
            Mould::Hash | Mould::Joint | Mould::As => continue,
        };
        made.label = label.take();
        if std::mem::take(&mut marked) {
            made.label = made.names.first().cloned();
        }
        out.push(made);
    }
    out
}

/// What stands before the `=` of a `let`, with its value.
pub(crate) fn binding(mut bits: Vec<Bit>, value: Option<Expr>, line: u32, end: u32) -> Binding {
    let joint = bits.iter().any(|bit| matches!(bit.mould, Mould::Joint | Mould::As));
    if !joint && bits.len() > 1 {
        if let Mould::Word(name) = &mut bits[0].mould {
            let name = std::mem::take(name);
            bits.remove(0);
            return Binding { name: Some(name), params: params(bits), pattern: Pattern::default(), value, line, end };
        }
    }
    let pattern = pattern(bits, line);
    let name = if pattern.whole && pattern.names.len() == 1 { pattern.names.first().cloned() } else { None };
    Binding { name, params: Vec::new(), pattern, value, line, end }
}

/// `open M`, `include struct ... end`. What a functor makes has a name only for
/// a module that includes it.
pub(crate) fn opened(shape: Shape, whole: bool, line: u32, end: u32) -> Expr {
    let mut items = shape.given;
    match shape.path {
        Some(path) if items.is_empty() => return Expr::new(Node::Open(path, whole), line, end),
        Some(path) => items.push(Expr::new(Node::Open(path, whole), line, end)),
        None => items.extend(shape.items),
    }
    Expr::new(Node::Structure(items), line, end)
}

/// `(module struct ... end)`
pub(crate) fn packed(mut shape: Shape, line: u32, end: u32) -> Expr {
    shape.given.extend(shape.items);
    match shape.given.is_empty() {
        true => Expr::nothing(line, end),
        false => Expr::new(Node::Structure(shape.given), line, end),
    }
}

/// `class type name = object ... end`
pub(crate) fn class_type(name: String, body: Expr, line: u32, end: u32) -> Expr {
    let items = match body.node {
        Node::Object(_, items) => items,
        _ => Vec::new(),
    };
    let shape = Shape { items, ..Shape::default() };
    Expr::new(Node::Module(Box::new(Module { name, kind: true, shape })), line, end)
}

/// `[a; b]`: values side by side, unless lines stand between them.
pub(crate) fn list(value: Expr) -> Expr {
    let (line, end) = (value.line, value.end);
    match value.node {
        Node::Block(items) if !items.iter().any(|item| matches!(item.node, Node::Let(_) | Node::Module(_) | Node::Open(..))) => {
            Expr::new(Node::Group(items), line, end)
        }
        node => Expr::new(node, line, end),
    }
}

/// `method run x = ...`, `val mutable size = 0`, `method virtual run : t`
pub(crate) fn member(method: bool, made: Binding) -> Option<Node> {
    Some(match (&made.name, &made.value) {
        (None, _) => return None,
        _ if !method => Node::Attribute(Box::new(made)),
        (Some(name), None) => Node::Declared(name.clone()),
        _ => Node::Action(Box::new(made)),
    })
}

/// The lines of a block. One value alone is that value.
pub(crate) fn block(mut items: Vec<Expr>, line: u32) -> Expr {
    if items.is_empty() {
        return Expr::nothing(line, line);
    }
    if items.len() == 1 && !matches!(items[0].node, Node::Let(_) | Node::Module(_) | Node::Open(..)) {
        return items.pop().unwrap();
    }
    let (first, end) = (items.first().map_or(line, |item| item.line), items.last().map_or(line, |item| item.end));
    Expr::new(Node::Block(items), first, end)
}

/// The name an operator in brackets has: `( + )`, `( let* )`, `( .%() )`.
pub(crate) fn operator_name<'a>(texts: impl IntoIterator<Item = &'a [u8]>) -> String {
    texts.into_iter().map(String::from_utf8_lossy).collect()
}

/// The name in `~name:` and `?name:`.
pub(crate) fn label_name(text: &[u8]) -> String {
    String::from_utf8_lossy(&text[1..text.len() - 1]).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(piece: Piece) -> Part {
        Part { piece, line: 1, end: 1 }
    }

    /// Pieces from words: `M` is a module, `+` an operator, `.` and `#` themselves.
    fn read(src: &str) -> Expr {
        let piece = |word: &str| match word {
            "." => Piece::Dot,
            "#" => Piece::Hash,
            "new" => Piece::New,
            "!" => Piece::Sign,
            "()" => Piece::Value(Expr::new(Node::Unit, 1, 1)),
            _ if word.ends_with(':') => Piece::Label(word[1..word.len() - 1].into()),
            _ if word.starts_with(char::is_uppercase) => Piece::Upper(word.into()),
            _ if word.starts_with(char::is_alphanumeric) => Piece::Word(word.into()),
            _ => Piece::Operator(word.into()),
        };
        chain(src.split(' ').map(piece).map(part).collect(), 1)
    }

    fn show(expr: &Expr) -> String {
        let all = |items: &[Expr]| items.iter().map(show).collect::<Vec<_>>().join(" ");
        match &expr.node {
            Node::Constant => "0".into(),
            Node::Unit => "()".into(),
            Node::Name(name) => name.clone(),
            Node::New(name) => format!("new:{name}"),
            Node::Field(base, name) => format!("{}.{name}", show(base)),
            Node::Method(base, name) => format!("{}#{name}", show(base)),
            Node::Index(base, index) => format!("{}[{}]", show(base), show(index)),
            Node::Group(items) => format!("{{{}}}", all(items)),
            Node::Assign(left, right) => format!("{} := {}", show(left), show(right)),
            Node::Apply(head, args) => {
                let args = args.iter().map(|arg| arg.name.iter().map(|name| format!("{name}:")).collect::<String>() + &show(&arg.value));
                format!("{}({})", show(head), args.collect::<Vec<_>>().join(", "))
            }
            _ => "?".into(),
        }
    }

    #[test]
    fn a_chain_becomes_the_value_its_operators_make() {
        for (src, want) in [
            ("f x y", "f(x, y)"),
            ("f a . b M . x", "f(a.b, M.x)"),
            ("x |> f a |> M . g", "M.g(f(a, x))"),
            ("f a @@ g @@ x", "f(a, g(x))"),
            ("m >>= f", "f(m)"),
            ("Some x", "x"),
            ("M . Some", "0"),
            ("a + b * c", "{a b c}"),
            ("- a", "a"),
            ("a = - b", "{a b}"),
            ("a . x <- f b", "a.x := f(b)"),
            ("! r := x , y", "r := {x y}"),
            ("o # m x", "o#m(x)"),
            ("new M . c x", "new:M.c(x)"),
            ("a +! b", "+!(a, b)"),
            ("f ~k: v ()", "f(k:v, ())"),
            ("a && f b || c", "{a f(b) c}"),
        ] {
            assert_eq!(show(&read(src)), want, "{src}");
        }
    }

    #[test]
    fn what_a_let_binds_is_a_function_a_name_or_a_pattern() {
        let word = |name: &str| Bit { mould: Mould::Word(name.into()), line: 1 };
        let bit = |mould: Mould| Bit { mould, line: 1 };
        let made = binding(vec![word("f"), word("x"), bit(Mould::Mark), word("y")], None, 1, 1);
        assert_eq!(made.name.as_deref(), Some("f"));
        assert_eq!(made.params.len(), 2);
        assert_eq!(made.params[1].label.as_deref(), Some("y"));
        let made = binding(vec![word("a"), bit(Mould::Joint), word("b")], None, 1, 1);
        assert_eq!((made.name, made.pattern.names), (None, vec!["a".to_string(), "b".to_string()]));
        let made = binding(vec![bit(Mould::Upper), word("x"), bit(Mould::As), word("all")], None, 1, 1);
        assert_eq!((made.name, made.pattern.whole, made.pattern.names), (None, true, vec!["all".to_string(), "x".to_string()]));
    }

    #[test]
    fn what_is_too_deep_names_nothing() {
        let mut expr = Expr::new(Node::Name("x".into()), 1, 1);
        for _ in 0..MAX_DEPTH + 5 {
            expr = Expr::new(Node::Field(Box::new(expr), "y".into()), 1, 1);
        }
        assert!(expr.height <= MAX_DEPTH);
    }
}
