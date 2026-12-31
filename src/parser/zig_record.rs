//! What a Zig program records: one writer for both readers.
//!
//! A type is a value that gets its name from where it is stored, or from the
//! function that returns it: `fn List(comptime T: type) type { return struct
//! { ... }; }`. The functions in it are its members, and the first parameter of
//! one that is of that type is the object it is called on.

use super::d_tree::{Expr, Node, Routine, Type};
use super::r_record::{atom, Sink};
use super::zig_tree::is_plain;
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use crate::json::push_string;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

/// The type that a file is.
pub(crate) const THIS_FILE: &str = "@This";

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The types around what is read, the innermost last.
    owners: Vec<String>,
    /// What the block being read has handed on, if its value is used.
    handed: Option<Vec<String>>,
    /// Scratch buffer reused for event JSON strings.
    buf: String,
}

fn merged(mut atoms: Vec<String>) -> String {
    match atoms.len() {
        0 => "0".to_string(),
        1 => atoms.pop().unwrap(),
        n if n <= 8 => {
            let mut kept: Vec<&str> = Vec::with_capacity(n);
            let mut bytes = 7usize;
            for atom in &atoms {
                let text = atom.as_str();
                if !kept.contains(&text) {
                    bytes += text.len() + 1;
                    kept.push(text);
                }
            }
            if kept.len() == 1 {
                return atoms.swap_remove(0);
            }
            let mut out = String::with_capacity(bytes);
            out.push_str("[\"m\",[");
            for (i, text) in kept.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(text);
            }
            out.push_str("]]");
            out
        }
        n => {
            let mut seen = HashSet::with_capacity(n);
            let mut kept: Vec<&str> = Vec::with_capacity(n);
            let mut bytes = 7usize;
            for atom in &atoms {
                let text = atom.as_str();
                if seen.insert(text) {
                    bytes += text.len() + 1;
                    kept.push(text);
                }
            }
            if kept.len() == 1 {
                return atoms.swap_remove(0);
            }
            let mut out = String::with_capacity(bytes);
            out.push_str("[\"m\",[");
            for (i, text) in kept.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(text);
            }
            out.push_str("]]");
            out
        }
    }
}

fn last(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or_default()
}

/// Types have names like `Type`, and functions that result in one too.
fn is_type(path: &str) -> bool {
    last(path).starts_with(char::is_uppercase)
}

/// The type that `of` stands for: `A.B` for `A.B`, `A` for `A(u8)`.
fn class_of(of: &Expr) -> Option<String> {
    match &of.node {
        Node::Call(callee, _) => class_of(callee).filter(|path| is_type(path)),
        Node::Member(base, name, _) if of.path().is_none() => class_of(base).map(|base| format!("{base}.{name}")),
        _ => of.path(),
    }
}

/// The type of what `A{ ... }`, `A.init(b)` and `A(u8).init(b)` make.
fn made(value: &Expr) -> Option<String> {
    let Node::Call(callee, _) = &value.node else { return None };
    let class = match &callee.node {
        Node::Member(base, name, _) if name.starts_with("init") => class_of(base)?,
        _ => class_of(callee)?,
    };
    (class == "self" || is_type(&class)).then_some(class)
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer { sink, types: BTreeMap::new(), owners: Vec::new(), handed: None, buf: String::with_capacity(128) };
        writer.statement(program);
        if let Node::Body(items) = &program.node {
            items.iter().for_each(|item| writer.field(item));
        }
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let class = match class {
            // A file is a type too.
            Some(class) if class == "self" => Some(self.owners.last().map_or(THIS_FILE, String::as_str).to_string()),
            class => class,
        };
        let Some(class) = class.filter(|_| !name.is_empty()) else { return };
        if let Some(known) = self.types.get_mut(name) {
            if known.as_deref() != Some(class.as_str()) {
                *known = None;
            }
        } else {
            self.types.insert(name.to_string(), Some(class));
        }
    }

    /// `name: of`. The type may be the result of a call.
    fn declare(&mut self, name: &str, of: Option<&Expr>, line: u32) {
        let Some(of) = of else { return };
        self.typed(name, class_of(of));
        let mut calls = Vec::new();
        self.calls_in(of, &mut calls);
        self.effect(&merged(calls), line);
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.statement(arm)),
            Node::Try(_) => {}
            // What is done instead of a value follows what fails to make it.
            Node::Merge(items) if matches!(items.last(), Some(Expr { node: Node::Branch(_), .. })) => {
                let (other, items) = items.split_last().expect("there is a last item");
                let mut atoms = Vec::new();
                items.iter().for_each(|item| self.value(item, &mut atoms));
                self.effect(&merged(atoms), expr.line);
                self.statement(other);
            }
            Node::While(test, body) => {
                self.statement(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => {
                let value = value.as_deref().map(|value| self.merge(value));
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{},{}]", expr.line, value.as_deref().unwrap_or("0"));
                self.sink.event(&self.buf);
            }
            Node::Case(items) => {
                let mut atoms = Vec::new();
                items.iter().for_each(|item| self.value(item, &mut atoms));
                match &mut self.handed {
                    Some(handed) => handed.append(&mut atoms),
                    None => self.effect(&merged(atoms), expr.line),
                }
            }
            Node::Pair(binds, arm) if matches!(binds.node, Node::Body(_) | Node::Assign(..)) => {
                self.statement(binds);
                self.statement(arm);
            }
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Routine(routine) => self.define(routine, expr),
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                let imports = modules.iter().map(|module| Import {
                    line: expr.line,
                    module: module.path.clone(),
                    name: module.name.clone(),
                    alias: module.alias.clone(),
                    kind: if module.open { IMPORT_STAR } else { IMPORT_MODULE },
                });
                self.sink.facts().imports.extend(imports);
            }
            Node::Declared(of, name) => self.declare(name, of.as_deref(), expr.line),
            _ => {
                let value = self.merge(expr);
                self.effect(&value, expr.line);
            }
        }
    }

    /// Reads the arm of a value: one that is no block results in what it holds.
    fn arm(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.arm(arm)),
            Node::Pair(binds, arm) if matches!(binds.node, Node::Body(_) | Node::Assign(..)) => {
                self.statement(binds);
                self.arm(arm);
            }
            Node::Body(_) | Node::Return(_) | Node::Assign(..) | Node::While(..) | Node::Try(_) | Node::Case(_) => self.statement(expr),
            _ => {
                let mut atoms = Vec::new();
                self.value(expr, &mut atoms);
                self.handed.get_or_insert_with(Vec::new).append(&mut atoms);
            }
        }
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.buf.clear();
            let _ = write!(self.buf, "[\"x\",{line},{value}]");
            self.sink.event(&self.buf);
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.buf.push(',');
            }
            push_string(&mut self.buf, name);
        }
        let _ = write!(self.buf, "],{value},{}]", u8::from(weak));
        self.sink.event(&self.buf);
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
            Node::Declared(of, name) => {
                self.declare(name, of.as_deref(), expr.line);
                atoms.push(atom(name));
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, atoms),
            // A subscript picks an element, so it is not the value read; the
            // calls in it still run.
            Node::Index(base, inner) | Node::Instance(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(binds, _) if matches!(binds.node, Node::Body(_) | Node::Assign(..)) => self.block(expr, atoms),
            Node::Pair(_, value) => self.value(value, atoms),
            Node::Branch(arms) if is_plain(expr) => arms.iter().for_each(|(test, arm)| {
                test.iter().for_each(|test| self.value(test, atoms));
                self.value(arm, atoms);
            }),
            Node::Body(_) | Node::Branch(_) | Node::Try(_) | Node::While(..) | Node::Case(_) => self.block(expr, atoms),
            Node::Assign(target, ..) => {
                self.statement(expr);
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            Node::Return(_) | Node::Routine(_) | Node::Type(_) | Node::Import(_) => self.statement(expr),
        }
    }

    /// `blk: { ... break :blk value; }`, `switch (a) { b => { ... }, else => c }`
    fn block(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let around = self.handed.replace(Vec::new());
        self.arm(expr);
        atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)], read: impl Fn(&mut Self, &Expr)) {
        for (at, (test, arm)) in arms.iter().enumerate() {
            if at > 0 {
                self.sink.event("[\"e\"]");
            }
            match test {
                Some(test) => self.statement(test),
                None if at > 0 => self.sink.event("[\"f\"]"),
                None => {}
            }
            if at == 0 {
                self.sink.event("[\"b\"]");
            }
            read(self, arm);
        }
        if !arms.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn expose(&mut self, shown: bool) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut().filter(|_| shown) {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    /// A type holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let around = self.handed.take();
        let name = of.name.clone().unwrap_or_else(|| format!("<anonymous>@{}", expr.line));
        self.sink.contain(name.clone(), Vec::new(), expr.line);
        self.expose(expr.shown);
        self.owners.push(name);
        for item in &of.body {
            self.statement(item);
            self.field(item);
        }
        self.owners.pop();
        self.sink.close(expr.end);
        self.handed = around;
    }

    /// `self.name` is the field that `name` declares.
    fn field(&mut self, item: &Expr) {
        let field = match &item.node {
            Node::Assign(field, ..) => &field.node,
            node => node,
        };
        if let Node::Declared(Some(of), name) = field {
            self.typed(&format!("self.{name}"), class_of(of));
        }
    }

    fn define(&mut self, routine: &Routine, expr: &Expr) {
        let around = self.handed.take();
        let owner = self.sink.owner();
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        let object = self.object(routine.params.first(), &owner);
        if object.is_some() {
            names.remove(0);
        }
        self.sink.open_in(routine.name.clone().unwrap_or_default(), owner, names, expr.line);
        self.expose(expr.shown);
        if let Some(object) = object.filter(|object| object != "self" && object != "_") {
            self.bind(&[object], &atom("self"), expr.line, false);
        }
        for param in &routine.params {
            match &param.node {
                Node::Declared(..) => self.statement(param),
                _ => {
                    let mut calls = Vec::new();
                    self.calls_in(param, &mut calls);
                    self.effect(&merged(calls), param.line);
                }
            }
        }
        routine.body.iter().for_each(|item| self.statement(item));
        self.sink.close(expr.end);
        self.handed = around;
    }

    /// The name that a function of `owner` gives the object it is called on.
    fn object(&self, first: Option<&Expr>, owner: &str) -> Option<String> {
        let Node::Declared(of, name) = &first?.node else { return None };
        let class = of.as_deref().and_then(class_of);
        let own = |class: String| {
            let class = self.types.get(&class).cloned().flatten().unwrap_or(class);
            class == "self" || last(&class) == owner
        };
        let own = name == "self" || class.is_some_and(own);
        (own && !owner.is_empty()).then(|| name.clone())
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            // `Self{ ... }` makes one of the type around it.
            Node::Name(name) if name == "self" => (self.owners.last().cloned().unwrap_or_default(), "0".to_string(), callee.line),
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => (callee.path().unwrap_or_else(|| format!(".{name}")), self.merge(base), *line),
            _ => (String::new(), String::new(), callee.line),
        };
        // `f(x)(y)`: what is called has no name to follow.
        if path.is_empty() {
            self.value(callee, atoms);
            args.iter().for_each(|arg| self.value(arg, atoms));
            return;
        }
        let index = self.sink.call(path, line);
        let mut out = String::with_capacity(16 + receiver.len() + args.len() * 12);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            self.push_argument(arg, &mut out);
        }
        out.push_str("]]");
        atoms.push(out);
    }

    /// `value`, `.name = value`
    fn push_argument(&mut self, arg: &Expr, out: &mut String) {
        if let Node::Pair(key, value) = &arg.node {
            if let Node::Declared(_, name) = &key.node {
                out.push_str("[\"k\",");
                push_string(out, name);
                out.push(',');
                out.push_str(&self.merge(value));
                out.push(']');
                return;
            }
        }
        out.push_str(&self.merge(arg));
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        // `const Node = Ast.Node;`
        let made = if matches!(&target.node, Node::Declared(None, _)) {
            made(value).or_else(|| value.path().filter(|path| is_type(path)))
        } else {
            None
        };
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        if !calls.is_empty() {
            let calls = merged(calls);
            self.effect(&calls, expr.line);
        }
        self.bind(&names, &value, expr.line, weak);
        if let Node::Declared(None, name) = &target.node {
            self.typed(name, made);
        }
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(path),
            (Node::Declared(of, name), _) => {
                self.declare(name, of.as_deref(), target.line);
                names.push(name.clone());
            }
            (Node::Merge(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            (Node::Index(base, inner), _) => {
                inner.iter().for_each(|inner| self.calls_in(inner, calls));
                *weak = true;
                self.targets(base, names, calls, weak);
            }
            (Node::Member(base, ..), _) => {
                *weak = true;
                self.targets(base, names, calls, weak);
            }
            _ => self.calls_in(target, calls),
        }
    }
}
