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
    fn open(&mut self, name: String, params: Vec<String>, line: u32) {
        self.open_in(name, String::new(), params, line);
    }
    /// Opens a function of the type or the module `owner`.
    fn open_in(&mut self, name: String, owner: String, params: Vec<String>, line: u32);
    /// Opens a type or a module: what follows is written around it, and the
    /// functions in it are its members.
    fn contain(&mut self, name: String, bases: Vec<String>, line: u32) {
        let owner = self.owner();
        self.contain_in(name, owner, bases, line);
    }
    /// Opens a type of the module `owner`.
    fn contain_in(&mut self, name: String, owner: String, bases: Vec<String>, line: u32) {
        let _ = owner;
        self.contain(name, bases, line);
    }
    /// The type or the module whose body is being read.
    fn owner(&self) -> String;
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

pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_string(&mut out, text);
    out
}

pub(crate) fn atom(path: &str) -> String {
    format!("[\"n\",{}]", quoted(path))
}

pub(crate) struct Writer<'s, S: Sink>(pub &'s mut S);

impl<S: Sink> Writer<'_, S> {
    /// Reads an expression for its events.
    pub(crate) fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Block(items) => items.iter().for_each(|item| self.statement(item)),
            Node::If(test, then, other) => self.branch(test, then, other.as_deref(), None),
            Node::For(name, over, body) => {
                self.0.event("[\"b\"]");
                let over = self.merge(over);
                self.0.event(&format!("[\"a\",{},[{}],{over},0]", expr.line, quoted(name)));
                self.statement(body);
                self.0.event("[\"j\"]");
            }
            Node::While(test, body) => {
                if let Some(test) = test {
                    self.plain(test);
                }
                self.0.event("[\"b\"]");
                self.statement(body);
                self.0.event("[\"j\"]");
            }
            Node::Assign(target, value) => self.assign(target, value, expr.line),
            _ => self.plain(expr),
        }
    }

    fn plain(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.0.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn merge(&mut self, expr: &Expr) -> String {
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged(atoms)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Text(_) => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            // A subscript picks an element and is not the value read; the calls
            // in it still run.
            Node::Index(base, args) => {
                self.value(base, atoms);
                self.subscripts(args, atoms);
            }
            Node::Call(callee, args) => self.called(callee, None, args, atoms),
            Node::Pipe(left, right) => {
                let input = self.merge(left);
                match &right.node {
                    Node::Call(callee, args) => self.called(callee, Some(input), args, atoms),
                    _ if right.path().is_some() => self.called(right, Some(input), &[], atoms),
                    _ => {
                        atoms.extend((input != "0").then_some(input));
                        self.value(right, atoms);
                    }
                }
            }
            Node::Assign(target, value) => {
                self.assign(target, value, expr.line);
                atoms.extend(target.named().map(|path| atom(&path)));
            }
            // A body in braces is a function of its own; one expression belongs
            // to the function around it.
            Node::Function(function) => match function.body.node {
                Node::Block(_) => self.function(format!("<anonymous>@{}", expr.line), function, expr.line),
                _ => {
                    function.params.iter().filter_map(|param| param.value.as_ref()).for_each(|value| self.value(value, atoms));
                    self.value(&function.body, atoms);
                }
            },
            Node::If(test, then, other) => self.branch(test, then, other.as_deref(), Some(atoms)),
            Node::For(..) | Node::While(..) => self.statement(expr),
            Node::Block(items) => {
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
            }
        }
    }

    /// `if`: the values of the arms go to `atoms`, or are events of their arm.
    fn branch(&mut self, test: &Expr, then: &Expr, other: Option<&Expr>, mut atoms: Option<&mut Vec<String>>) {
        self.plain(test);
        self.0.event("[\"b\"]");
        self.arm(then, atoms.as_deref_mut());
        let mut rest = other;
        while let Some(arm) = rest {
            self.0.event("[\"e\"]");
            rest = match &arm.node {
                Node::If(test, then, other) => {
                    self.plain(test);
                    self.arm(then, atoms.as_deref_mut());
                    other.as_deref()
                }
                _ => {
                    self.0.event("[\"f\"]");
                    self.arm(arm, atoms.as_deref_mut());
                    None
                }
            };
        }
        self.0.event("[\"j\"]");
    }

    fn arm(&mut self, arm: &Expr, atoms: Option<&mut Vec<String>>) {
        match atoms {
            Some(atoms) => self.value(arm, atoms),
            None => self.statement(arm),
        }
    }

    fn subscripts(&mut self, args: &[Arg], atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        args.iter().filter_map(|arg| arg.value.as_ref()).for_each(|value| self.value(value, &mut inner));
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn function(&mut self, name: String, function: &Function, line: u32) {
        let params = function.params.iter().filter_map(|param| param.name.clone()).collect();
        self.0.open(name, params, line);
        for param in &function.params {
            // A default is what the parameter holds when nothing is passed.
            if let (Some(name), Some(default)) = (&param.name, &param.value) {
                let value = self.merge(default);
                if value != "0" {
                    self.0.event(&format!("[\"a\",{},[{}],{value},1]", default.line, quoted(name)));
                }
            }
        }
        self.statement(&function.body);
        self.0.close(function.end);
    }

    fn called(&mut self, callee: &Expr, input: Option<String>, args: &[Arg], atoms: &mut Vec<String>) {
        let name = callee.named();
        match name.as_deref() {
            Some("return") => {
                let value = args.first().and_then(|arg| arg.value.as_ref()).map(|value| self.merge(value));
                let value = value.or(input).unwrap_or_else(|| "0".to_string());
                return self.0.event(&format!("[\"r\",{},{value}]", callee.line));
            }
            Some(word @ ("library" | "require" | "source")) if self.attached(word, args, callee.line) => return,
            _ => {}
        }
        let (path, receiver, line) = match (&callee.node, name) {
            (Node::Member(base, _, line), Some(path)) => (path, base.path().map_or("0".to_string(), |base| atom(&base)), *line),
            (Node::Member(base, field, line), None) => (format!(".{field}"), self.merge(base), *line),
            (_, Some(path)) => (path, "0".to_string(), callee.line),
            // `f(x)(y)`: what is called has no name.
            _ => {
                atoms.extend(input.filter(|input| input != "0"));
                self.value(callee, atoms);
                return args.iter().filter_map(|arg| arg.value.as_ref()).for_each(|value| self.value(value, atoms));
            }
        };
        let index = self.0.call(path, line);
        let args = self.arguments(args, input);
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", args.join(",")));
    }

    /// The arguments of a call. A piped value is the first one, or stands where
    /// its placeholder does: `.` for `%>%`, `_` for `|>`.
    fn arguments(&mut self, args: &[Arg], mut input: Option<String>) -> Vec<String> {
        let mut out = Vec::with_capacity(args.len() + 1);
        for arg in args {
            let placeholder = matches!(&arg.value, Some(Expr { node: Node::Name(name), .. }) if name == "." || name == "_");
            let value = match (&arg.value, input.take_if(|_| placeholder)) {
                (_, Some(input)) => input,
                (Some(value), None) => self.merge(value),
                (None, None) => "0".to_string(),
            };
            out.push(match &arg.name {
                Some(name) => format!("[\"k\",{},{value}]", quoted(name)),
                None => value,
            });
        }
        if let Some(input) = input {
            out.insert(0, input);
        }
        out
    }

    /// `library(dplyr)`, `require("dplyr")`, `source("util.R")`: false when the
    /// name is computed.
    fn attached(&mut self, word: &str, args: &[Arg], line: u32) -> bool {
        if args.iter().any(|arg| arg.name.as_deref() == Some("character.only")) {
            return false;
        }
        let first = args.first().filter(|arg| matches!(arg.name.as_deref(), None | Some("package" | "file")));
        let module = match first.and_then(|arg| arg.value.as_ref()).map(|value| &value.node) {
            Some(Node::Text(module)) => module.clone(),
            Some(Node::Name(module)) if word != "source" => module.clone(),
            _ => return false,
        };
        let alias = module.clone();
        self.0.facts().imports.push(Import { line, module, alias, kind: IMPORT_STAR, ..Import::default() });
        true
    }

    fn assign(&mut self, target: &Expr, value: &Expr, line: u32) {
        if let (Node::Function(function), Some(path)) = (&value.node, target.named()) {
            let name = match &target.node {
                Node::Member(_, field, _) => field.clone(),
                _ => path,
            };
            return self.function(name, function, target.line);
        }
        let class = value.class();
        let mut value = self.merge(value);
        let mut calls = Vec::new();
        let mut weak = 0;
        let mut at = target;
        // `names(x)[2] <- "b"` stores into `x`, by way of `names<-`.
        let path = loop {
            if let Some(path) = at.named() {
                break path;
            }
            match &at.node {
                Node::Index(base, args) => {
                    self.subscripts(args, &mut calls);
                    at = base;
                }
                Node::Member(base, ..) => at = base,
                Node::Call(callee, args) => {
                    let first = args.first().and_then(|arg| arg.value.as_ref());
                    let (Some(name), Some(first)) = (callee.named(), first) else { return self.effect(&value, line) };
                    let index = self.0.call(format!("{name}<-"), callee.line);
                    let mut passed = vec![first.path().map_or("0".to_string(), |path| atom(&path))];
                    passed.append(&mut self.arguments(&args[1..], None));
                    passed.push(value);
                    value = format!("[\"c\",{index},0,[{}]]", passed.join(","));
                    at = first;
                }
                _ => return self.effect(&value, line),
            }
            weak = 1;
        };
        let calls = merged(calls);
        self.effect(&calls, line);
        self.0.event(&format!("[\"a\",{line},[{}],{value},{weak}]", quoted(&path)));
        if let Some(class) = class.filter(|_| weak == 0) {
            self.0.facts().vars.push((path, class));
        }
    }
}
