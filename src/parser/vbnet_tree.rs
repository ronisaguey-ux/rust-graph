//! The tree both readers of Visual Basic build: `src/parser/vbnet.rs` from
//! tokens and `src/deep_facts/vbnet.rs` from the CST. What it records is in
//! `vbnet_record.rs`. Case means nothing in Visual Basic: names are in lower
//! case.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, a text, a jump: names nothing.
    Constant,
    Name(String),
    /// What the `With` around it is about: the left of `.a`.
    Subject,
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// `(a, b)`, `{a, b}`
    List(Vec<Expr>),
    /// `a.b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    /// `a(b)`: a call or an element.
    Call(Box<Expr>, Vec<Expr>),
    /// `Byte()`, `New Byte(4) {}`
    Array(Box<Expr>, Vec<Expr>),
    /// `New a(b)`; without a type for `New With {...}`.
    New(Option<Box<Expr>>, Vec<Expr>),
    /// `New a(b) With {.c = d}`, `New a From {b}`: what it makes, and the
    /// values it starts with.
    Filled(Box<Expr>, Vec<Expr>),
    /// `a As b`
    Typed(Box<Expr>, Box<Expr>),
    /// `a:=b`
    Named(Box<Expr>, Box<Expr>),
    /// The target and the value, and whether the target keeps what it had.
    Assign(Box<Expr>, Box<Expr>, bool),
    /// `Dim a, b As c = d`
    Declare(Vec<Expr>),
    /// `From a In b Where c`
    Query(Vec<Expr>),
    Routine(Box<Routine>),
    Type(Box<Type>),
    /// The statements of a body.
    Body(Vec<Expr>),
    /// The condition of each arm, and the arm; `Else` has none.
    Branch(Vec<(Option<Expr>, Expr)>),
    While(Box<Expr>, Box<Expr>),
    /// `Do ... Loop While a`
    Repeat(Box<Expr>, Box<Expr>),
    With(Box<Expr>, Box<Expr>),
    Try(Box<Try>),
    Return(Option<Box<Expr>>),
    Import(Vec<Module>),
    /// Only in a body, until the statement around it is built.
    Clause(Clause, Option<Box<Expr>>),
}

/// What divides the body of a statement or says more about a type.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clause {
    /// `ElseIf a Then`, `Case a`
    Arm,
    /// `Else`, `Case Else`
    Else,
    Catch,
    Finally,
    /// `Inherits a`, `Implements a, b`
    Bases,
}

#[derive(Default)]
pub(crate) struct Routine {
    /// None in an expression.
    pub name: Option<String>,
    pub private: bool,
    pub params: Vec<Expr>,
    /// The declared type of what it results in.
    pub result: Option<Expr>,
    pub body: Option<Expr>,
    /// The body holds the accessors of a property or an event.
    pub property: bool,
}

pub(crate) struct Type {
    pub name: String,
    pub private: bool,
    pub bases: Vec<Expr>,
    pub body: Expr,
}

pub(crate) struct Try {
    pub body: Expr,
    /// The error, and the handler.
    pub handlers: Vec<(Option<Expr>, Expr)>,
    pub last: Option<Expr>,
}

#[derive(Clone)]
pub(crate) struct Module {
    pub path: String,
    pub alias: String,
}

/// The name in a word: `[a]`, `a$`, `<a>`.
pub(crate) fn name(text: &[u8]) -> String {
    let text = text.strip_prefix(b"[").and_then(|text| text.strip_suffix(b"]")).unwrap_or(text);
    let text = match text {
        [head @ .., b'$' | b'%' | b'&' | b'!' | b'#' | b'@'] if !head.is_empty() => head,
        _ => text,
    };
    let text = String::from_utf8_lossy(text).to_lowercase();
    match &text[..] {
        "me" | "myclass" => "self".to_string(),
        _ => text,
    }
}

impl Node {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        match self {
            Node::Constant | Node::Name(_) | Node::Subject | Node::Import(_) => {}
            Node::Return(inner) | Node::Clause(_, inner) => inner.iter().for_each(|inner| see(inner)),
            Node::Merge(items) | Node::List(items) | Node::Declare(items) | Node::Query(items) | Node::Body(items) => {
                items.iter().for_each(see);
            }
            Node::Member(inner, ..) => see(inner),
            Node::New(base, items) => {
                base.iter().for_each(|base| see(base));
                items.iter().for_each(see);
            }
            Node::Call(base, items) | Node::Array(base, items) | Node::Filled(base, items) => {
                see(base);
                items.iter().for_each(see);
            }
            Node::Typed(left, right) | Node::Named(left, right) | Node::Assign(left, right, _) => {
                see(left);
                see(right);
            }
            Node::While(left, right) | Node::Repeat(left, right) | Node::With(left, right) => {
                see(left);
                see(right);
            }
            Node::Routine(routine) => routine.params.iter().chain(&routine.result).chain(&routine.body).for_each(see),
            Node::Type(of) => {
                of.bases.iter().for_each(&mut *see);
                see(&of.body);
            }
            Node::Branch(arms) => arms.iter().for_each(|(test, arm)| {
                test.iter().for_each(&mut *see);
                see(arm);
            }),
            Node::Try(parts) => {
                see(&parts.body);
                for (error, handler) in &parts.handlers {
                    error.iter().for_each(&mut *see);
                    see(handler);
                }
                parts.last.iter().for_each(see);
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
        Expr { node, line, end, height: below + 1 }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    pub(crate) fn body(items: Vec<Expr>, line: u32, end: u32) -> Expr {
        Expr::new(Node::Body(items), line, end)
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Merge(mut items) if right.height < MAX_DEPTH => {
                let height = left.height.max(right.height + 1);
                items.push(right);
                Expr { node: Node::Merge(items), line, end, height }
            }
            node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line, end),
        }
    }

    /// `op inner`: an operator before a value leaves what it names the same.
    pub(crate) fn prefixed(inner: Expr, line: u32) -> Expr {
        Expr { line, ..inner }
    }

    pub(crate) fn assign(left: Expr, right: Expr, keeps: bool) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Assign(Box::new(left), Box::new(right), keeps), line, end)
    }

    /// `a As b`. `a As New b(c)` also stores.
    pub(crate) fn typed(left: Expr, of: Expr) -> Expr {
        let (line, end) = (left.line, of.end);
        match of.made() {
            Some(class) => {
                let class = Expr::new(class, of.line, of.line);
                Expr::assign(Expr::new(Node::Typed(Box::new(left), Box::new(class)), line, line), of, false)
            }
            None => Expr::new(Node::Typed(Box::new(left), Box::new(of)), line, end),
        }
    }

}
