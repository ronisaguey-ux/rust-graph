//! What an R program records: one writer for both readers.
//!
//! `src/parser/r.rs` builds an `Expr` from tokens and `src/deep_facts/r.rs`
//! from the CST. R has no statements, only expressions, so an `Expr` is read
//! in one of two ways: for its events, or for the value it hands on.

use super::fortran::{merged, MAX_DEPTH};
use crate::facts::{Facts, Import, IMPORT_STAR};
use crate::json::push_string;

pub(crate) struct Expr {
    node: Node,
    line: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, `TRUE`, `NULL`: names nothing.
    Constant,
    Text(String),
    Name(String),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// `a$b`, `a@b`, `a::b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    Call(Box<Expr>, Vec<Arg>),
    Index(Box<Expr>, Vec<Arg>),
    Pipe(Box<Expr>, Box<Expr>),
    /// The target, then the value.
    Assign(Box<Expr>, Box<Expr>),
    Function(Box<Function>),
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    For(String, Box<Expr>, Box<Expr>),
    /// `while`, or `repeat` when it has no condition.
    While(Option<Box<Expr>>, Box<Expr>),
    Block(Vec<Expr>),
}

pub(crate) struct Arg {
    pub name: Option<String>,
    pub value: Option<Expr>,
}

pub(crate) struct Function {
    pub params: Vec<Arg>,
    pub body: Expr,
    pub end: u32,
}

/// Where the record goes.
pub(crate) trait Sink {
    fn facts(&mut self) -> &mut Facts;
    fn event(&mut self, text: &str);
    fn call(&mut self, path: String, line: u32) -> usize;
    /// Opens a function: what follows is written onto it until `close`.
    fn open(&mut self, name: String, params: Vec<String>, line: u32);
    fn close(&mut self, end: u32);
}

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32) -> Expr {
        let args = |args: &[Arg]| args.iter().filter_map(|arg| arg.value.as_ref()).map(|value| value.height).max().unwrap_or(0);
        let all = |items: &[Expr]| items.iter().map(|item| item.height).max().unwrap_or(0);
        let below = match &node {
            Node::Constant | Node::Text(_) | Node::Name(_) => 0,
            Node::Merge(items) | Node::Block(items) => all(items),
            Node::Member(base, ..) => base.height,
            Node::Call(base, list) | Node::Index(base, list) => base.height.max(args(list)),
            Node::Pipe(left, right) | Node::Assign(left, right) | Node::For(_, left, right) => left.height.max(right.height),
            Node::Function(function) => function.body.height.max(args(&function.params)),
            Node::If(test, then, other) => {
                test.height.max(then.height).max(other.as_ref().map_or(0, |other| other.height))
            }
            Node::While(test, body) => body.height.max(test.as_ref().map_or(0, |test| test.height)),
        };
        if below >= MAX_DEPTH {
            return Expr { node: Node::Constant, line, height: 1 };
        }
        Expr { node, line, height: below + 1 }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn binary(op: &[u8], left: Expr, right: Expr) -> Expr {
        let line = left.line;
        match op {
            b"<-" | b"<<-" | b"=" => Expr::new(Node::Assign(Box::new(left), Box::new(right)), line),
            b"->" | b"->>" => Expr::new(Node::Assign(Box::new(right), Box::new(left)), line),
            b"|>" | b"%>%" => Expr::new(Node::Pipe(Box::new(left), Box::new(right)), line),
            _ => match left.node {
                Node::Merge(mut items) if right.height < MAX_DEPTH => {
                    let height = left.height.max(right.height + 1);
                    items.push(right);
                    Expr { node: Node::Merge(items), line, height }
                }
                node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line),
            },
        }
    }

    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// The parameter a bare name declares.
    pub(crate) fn name(self) -> Option<String> {
        match self.node {
            Node::Name(name) => Some(name),
            _ => None,
        }
    }

    /// `a`, `a$b`, `pkg::a`: the dotted path the other languages write.
    fn path(&self) -> Option<String> {
        match &self.node {
            Node::Name(name) => Some(name.clone()),
            Node::Member(base, field, _) => Some(format!("{}.{field}", base.path()?)),
            _ => None,
        }
    }

    /// The path of what is called or assigned, where a string is a name too.
    fn named(&self) -> Option<String> {
        match &self.node {
            Node::Text(name) => Some(name.clone()),
            _ => self.path(),
        }
    }

    /// The class an instance is made of: `Repo(...)`, `Repo$new(...)`.
    fn class(&self) -> Option<String> {
        let Node::Call(callee, _) = &self.node else { return None };
        let path = match &callee.node {
            Node::Member(class, method, _) if method == "new" => class.path()?,
            _ => callee.path()?,
        };
        let class = path.rsplit('.').next()?;
        class.starts_with(|ch: char| ch.is_ascii_uppercase()).then(|| class.to_string())
    }
}

/// The name a token spells: without the backticks, or the quotes of a string.
pub(crate) fn unquote(text: &[u8]) -> String {
    let inner = match text {
        [b'`' | b'"' | b'\'', inner @ .., _] => inner,
        [b'r' | b'R', b'"' | b'\'', inner @ .., _] => {
            let inner = String::from_utf8_lossy(inner);
            let inner = inner.trim_matches('-');
            return inner.get(1..inner.len().saturating_sub(1)).unwrap_or_default().to_string();
        }
        _ => text,
    };
    String::from_utf8_lossy(inner).into_owned()
}

fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_string(&mut out, text);
    out
}

fn atom(path: &str) -> String {
    format!("[\"n\",{}]", quoted(path))
}
