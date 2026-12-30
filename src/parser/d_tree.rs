//! The tree both readers of Awk, D, Dart, Groovy, PHP, PowerShell, Swift, Perl, Solidity and Zig build,
//! each pair for its own language: `src/parser/d.rs` from tokens and
//! `src/deep_facts/d.rs` from the CST. What it records is in `awk_record.rs`, `d_record.rs`,
//! `dart_record.rs`, `groovy_record.rs`, `php_record.rs`, `powershell_record.rs`, `swift_record.rs`,
//! `perl_record.rs`, `solidity_record.rs` and `zig_record.rs`.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    /// It is declared public. Only PHP, Swift and Solidity say so.
    pub shown: bool,
    /// Per-language visibility/kind bits (fits in padding before `height`).
    pub swift_flags: u8,
    pub(super) height: u32,
}

pub(crate) enum Node {
    /// A number, a string, a basic type, `null`: names nothing.
    Constant,
    /// What a text says, where it may name something. Perl, PowerShell and Awk keep it.
    Text(String),
    Name(String),
    /// A name that is declared, and its type if there is one.
    Declared(Option<Box<Expr>>, String),
    /// The sides of an operator that only combines them, and what commas, `[]`
    /// and `{}` hold.
    Merge(Vec<Expr>),
    /// `a.b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    /// `a!(b)`, and Awk's `@f(b)`.
    Instance(Box<Expr>, Vec<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    Index(Box<Expr>, Vec<Expr>),
    /// `a: b`: a named argument, a field or an entry of an array.
    Pair(Box<Expr>, Box<Expr>),
    /// The target and the value, and whether the target is also read.
    Assign(Box<Expr>, Box<Expr>, bool),
    Routine(Box<Routine>),
    Type(Box<Type>),
    /// The statements of a body.
    Body(Vec<Expr>),
    /// The values of a `case`; `default` has none.
    Case(Vec<Expr>),
    /// The condition of each arm, and the arm; `else` has none.
    Branch(Vec<(Option<Expr>, Expr)>),
    While(Box<Expr>, Box<Expr>),
    Try(Box<Try>),
    Return(Option<Box<Expr>>),
    Import(Vec<Module>),
}

/// `int f(int a) { ... }`, and a function without a name.
#[derive(Default)]
pub(crate) struct Routine {
    pub name: Option<String>,
    pub params: Vec<Expr>,
    /// The contracts, and what stands in braces or after `=>`.
    pub body: Vec<Expr>,
    /// It is declared to result in nothing. Only Groovy says so.
    pub silent: bool,
}

/// `struct`, `class`, `interface`, `union`, `template`, `enum`.
#[derive(Default)]
pub(crate) struct Type {
    pub name: Option<String>,
    pub bases: Vec<Expr>,
    pub body: Vec<Expr>,
}

pub(crate) struct Try {
    pub body: Expr,
    /// The name the error gets, and the handler.
    pub handlers: Vec<(Option<String>, Expr)>,
    pub last: Option<Expr>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct Module {
    pub path: String,
    pub alias: String,
    /// The one thing imported from the module.
    pub name: String,
    /// All it declares can be used by its own name: `import a;`.
    pub open: bool,
    /// Who imports this module gets that one too: `public import a;`.
    pub shown: bool,
}

impl Node {
    pub(crate) fn each(&self, see: &mut dyn FnMut(&Expr)) {
        match self {
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Declared(None, _) | Node::Import(_) | Node::Return(None) => {}
            Node::Merge(items) | Node::Body(items) | Node::Case(items) => items.iter().for_each(see),
            Node::Member(inner, ..) | Node::Declared(Some(inner), _) | Node::Return(Some(inner)) => see(inner),
            Node::Call(base, items) | Node::Index(base, items) | Node::Instance(base, items) => {
                see(base);
                items.iter().for_each(see);
            }
            Node::Pair(left, right) | Node::Assign(left, right, _) | Node::While(left, right) => {
                see(left);
                see(right);
            }
            Node::Routine(routine) => routine.params.iter().chain(&routine.body).for_each(see),
            Node::Type(of) => of.bases.iter().chain(&of.body).for_each(see),
            Node::Branch(arms) => arms.iter().for_each(|(test, arm)| {
                test.iter().for_each(&mut *see);
                see(arm);
            }),
            Node::Try(parts) => {
                see(&parts.body);
                parts.handlers.iter().map(|(_, handler)| handler).chain(&parts.last).for_each(see);
            }
        }
    }
}

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32, end: u32) -> Expr {
        let mut below = 0;
        node.each(&mut |inner| below = below.max(inner.height));
        if below >= MAX_DEPTH {
            return Expr::nothing(line, end);
        }
        Expr { node, line, end, height: below + 1, shown: false, swift_flags: 0 }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1, shown: false, swift_flags: 0 }
    }

    pub(crate) fn body(items: Vec<Expr>, line: u32, end: u32) -> Expr {
        Expr::new(Node::Body(items), line, end)
    }

    /// `op inner`, `inner op`: what it names stays the same. `a++` reads `a`,
    /// where `a` alone would call it.
    pub(crate) fn marked(self, op: &[u8], line: u32, end: u32) -> Expr {
        match op {
            b"++" | b"--" => Expr::new(Node::Merge(vec![self]), line, end),
            _ => Expr { line, end, ..self },
        }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Merge(mut items) if right.height < MAX_DEPTH => {
                let height = left.height.max(right.height + 1);
                items.push(right);
                Expr { node: Node::Merge(items), line, end, height, shown: false, swift_flags: 0 }
            }
            node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line, end),
        }
    }

    /// `left = right`, `left += right`
    pub(crate) fn assign(op: &[u8], left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Assign(Box::new(left), Box::new(right), op != b"="), line, end)
    }

    /// `test ? left : right`
    pub(crate) fn choice(test: Expr, left: Expr, right: Expr) -> Expr {
        let (line, end) = (test.line, right.end);
        Expr::new(Node::Merge(vec![test, left, right]), line, end)
    }

    pub(crate) fn pair(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Pair(Box::new(left), Box::new(right)), line, end)
    }

    pub(crate) fn member(base: Expr, name: &[u8], at: u32) -> Expr {
        let (line, end) = (base.line, base.end);
        let base = if base.applies() { Expr::call(base, Vec::new(), end) } else { base };
        Expr::new(Node::Member(Box::new(base), text(name), at), line, at)
    }

    pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
        let line = callee.line;
        Expr::new(Node::Call(Box::new(callee), args), line, end)
    }

    /// `new inner`: `new A` calls `A` as `new A()` does, `new A[n]` does not.
    pub(crate) fn made(inner: Expr, line: u32) -> Expr {
        let end = inner.end;
        let node = match inner.node {
            Node::Index(_, items) => Node::Merge(items),
            _ if inner.path().is_some() => Node::Call(Box::new(inner), Vec::new()),
            node => node,
        };
        Expr::new(node, line, end)
    }

    /// `new class (args) bases { body }`
    pub(crate) fn nested(mut args: Vec<Expr>, bases: Vec<Expr>, body: Vec<Expr>, line: u32, end: u32) -> Node {
        let of = Type { name: Some(format!("<anonymous>@{line}")), bases, body };
        args.push(Expr::new(Node::Type(Box::new(of)), line, end));
        Node::Merge(args)
    }

    pub(crate) fn declared(name: &[u8], line: u32) -> Expr {
        Expr::new(Node::Declared(None, text(name)), line, line)
    }

    /// `of name`
    pub(crate) fn typed(of: Expr, name: &[u8], at: u32) -> Expr {
        let line = of.line;
        Expr::new(Node::Declared(Some(Box::new(of)), text(name)), line, at)
    }

    /// What commas hold together. As a statement each is one of its own.
    pub(crate) fn list(mut items: Vec<Expr>, statement: bool, line: u32, end: u32) -> Expr {
        match items.len() {
            1 => items.remove(0),
            _ if statement => Expr::body(items, line, end),
            _ => Expr::new(Node::Merge(items), line, end),
        }
    }

    /// `foreach (targets; list) body`. The items of the head are flat, `parts`
    /// says how many stand before the `;`.
    pub(crate) fn walked(mut head: Vec<Expr>, parts: usize, body: Expr, line: u32) -> Node {
        let list = head.split_off(parts.min(head.len()));
        let last = list.last().map_or(line, |item| item.end);
        let list = Expr::new(Node::Merge(list), line, last);
        let bound = Expr::new(Node::Assign(Box::new(Expr::new(Node::Merge(head), line, line)), Box::new(list), false), line, last);
        let end = body.end;
        let test = Expr::nothing(line, line);
        Node::Body(vec![bound, Expr::new(Node::While(Box::new(test), Box::new(body)), line, end)])
    }

    /// `for (first; test; step) body`, with the items between each `;`.
    pub(crate) fn counted(mut head: Vec<Vec<Expr>>, body: Expr, line: u32) -> Node {
        head.resize_with(3, Vec::new);
        let step = head.pop().unwrap_or_default();
        let test = Expr::new(Node::Merge(head.pop().unwrap_or_default()), line, line);
        let first = head.pop().unwrap_or_default();
        let end = body.end;
        let around = Expr::body(std::iter::once(body).chain(step).collect(), line, end);
        let turn = Expr::new(Node::While(Box::new(test), Box::new(around)), line, end);
        Node::Body(first.into_iter().chain([turn]).collect())
    }

    /// `do body while (test)`
    pub(crate) fn repeated(body: Expr, test: Option<Expr>, line: u32) -> Node {
        let end = body.end;
        let turn = Expr::new(Node::While(Box::new(Expr::nothing(line, line)), Box::new(body)), line, end);
        Node::Body(std::iter::once(turn).chain(test).collect())
    }

    /// `switch (of) { case a: ... default: ... }`. The labels are among the
    /// statements; those that follow each other share an arm. What stands
    /// before the first, such as the head of a `with`, is read first.
    pub(crate) fn switched(of: Expr, body: Expr, line: u32, end: u32) -> Node {
        let mut before = vec![Expr::new(Node::Merge(vec![of]), line, line)];
        let mut items = vec![body];
        while !items.iter().any(|item| matches!(item.node, Node::Case(_))) {
            match items.pop() {
                Some(Expr { node: Node::Body(inner), .. }) => {
                    before.append(&mut items);
                    items = inner;
                }
                last => {
                    before.extend(items.into_iter().chain(last));
                    return Node::Body(before);
                }
            }
        }
        let mut arms: Vec<(Option<Expr>, Vec<Expr>, u32)> = Vec::new();
        for item in items {
            let at = item.line;
            match (item.node, arms.last_mut()) {
                (Node::Case(values), Some((test, held, _))) if held.is_empty() => {
                    let values = test.take().filter(|_| !values.is_empty()).into_iter().chain(values).collect::<Vec<Expr>>();
                    *test = (!values.is_empty()).then(|| Expr::new(Node::Merge(values), at, at));
                }
                (Node::Case(values), _) => {
                    let test = (!values.is_empty()).then(|| Expr::new(Node::Merge(values), at, at));
                    arms.push((test, Vec::new(), at));
                }
                (node, Some((_, held, _))) => held.push(Expr { node, ..item }),
                (node, None) => before.push(Expr { node, ..item }),
            }
        }
        let arms = arms.into_iter().map(|(test, held, at)| {
            let last = held.last().map_or(at, |last| last.end);
            (test, Expr::body(held, at, last))
        });
        before.push(Expr::new(Node::Branch(arms.collect()), line, end));
        Node::Body(before)
    }

    /// `a`, `a.b`, `a!b.c`
    pub(crate) fn path(&self) -> Option<String> {
        match &self.node {
            Node::Name(name) => Some(name.clone()),
            Node::Instance(base, _) => base.path(),
            Node::Member(base, field, _) => Some(format!("{}.{field}", base.path()?)),
            _ => None,
        }
    }

    /// True for `a.map!f`: a function that gets what stands before the dot. A
    /// type has a capital letter.
    pub(crate) fn applies(&self) -> bool {
        match &self.node {
            Node::Instance(base, _) => matches!(&base.node, Node::Member(_, name, _) if !name.starts_with(char::is_uppercase)),
            _ => false,
        }
    }

    /// The names a parameter or a target declares.
    pub(crate) fn names(&self, names: &mut Vec<String>) {
        match &self.node {
            Node::Declared(_, name) => names.push(name.clone()),
            Node::Pair(inner, _) | Node::Assign(inner, ..) | Node::Index(inner, _) => inner.names(names),
            Node::Merge(items) => items.iter().for_each(|item| item.names(names)),
            _ => {}
        }
    }
}

/// `import a.b, c = d : e, f = g;`: the names after the `:` are of the last
/// module. `word` is `import`, `public import`, `static import`, or both.
pub(crate) fn imported(word: &[u8], modules: &[Expr], names: Option<&[Expr]>) -> Node {
    let shown = word.starts_with(b"public") || word.windows(6).any(|w| w == b"public");
    let qualified = word.starts_with(b"static") || word.windows(6).any(|w| w == b"static");
    let bound = |item: &Expr| match &item.node {
        Node::Assign(alias, of, _) => Some((alias.path()?, of.path()?, true)),
        _ => item.path().map(|path| (path.clone(), path, false)),
    };
    let mut found = Vec::new();
    for (index, module) in modules.iter().enumerate() {
        let Some((alias, path, renamed)) = bound(module) else { continue };
        let only = names.filter(|_| index + 1 == modules.len());
        if only.is_none() || renamed {
            found.push(Module { path: path.clone(), alias, name: String::new(), open: !renamed && !qualified, shown });
        }
        for (alias, name, _) in only.unwrap_or_default().iter().filter_map(&bound) {
            found.push(Module { path: path.clone(), alias, name, open: false, shown });
        }
    }
    Node::Import(found)
}

/// The values the members of an `enum` are given.
pub(crate) fn values(members: Vec<Expr>) -> Vec<Expr> {
    let given = members.into_iter().filter_map(|member| match member.node {
        Node::Assign(_, value, _) => Some(*value),
        _ => None,
    });
    given.collect()
}

/// The object a function belongs to is `self` in every language.
pub(crate) fn name(text: &[u8]) -> Node {
    match text {
        b"this" => Node::Name("self".to_string()),
        _ => Node::Name(self::text(text)),
    }
}

/// The name of a function: `~ this` is `~this`.
pub(crate) fn routine_name(name: &[u8]) -> String {
    if name.starts_with(b"~") { "~this".to_string() } else { text(name) }
}

fn text(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}
