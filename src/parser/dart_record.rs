//! What a Dart program records: one writer for both readers.
//!
//! A closure runs in the function around it: what it is handed comes from what
//! the function it is given to is called on, and what it results in is the value
//! that function gets. Only one that is stored under a name is a function. So is
//! a getter, and a value of an `enum`: naming one is a call.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::dart_tree::{is_class, made};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_HIDE, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The types around what is read, the innermost last.
    owners: Vec<String>,
    /// Nesting depth inside named routines (`define`). `0` is module or class body.
    routine_depth: u32,
    /// What the `return`s of the closure being read have handed on. None in a
    /// function.
    handed: Option<Vec<String>>,
    /// Scratch buffer reused for event formatting and qualified var keys.
    buf: String,
}

/// True for a closure of one value, which needs no block of its own.
fn is_value(body: &[Expr]) -> bool {
    match body {
        [] => true,
        [only] => matches!(
            only.node,
            Node::Constant | Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..)
        ),
        _ => false,
    }
}

fn params_of(routine: &Routine) -> Vec<String> {
    let mut names = Vec::new();
    routine.params.iter().for_each(|param| param.names(&mut names));
    names
}

/// The function that `var f = () { ... }` declares.
fn defined<'e>(target: &Expr, value: &'e Expr) -> Option<(String, &'e Routine)> {
    match (&target.node, &value.node) {
        (Node::Declared(_, name), Node::Routine(routine)) if routine.name.is_none() => Some((name.clone(), routine)),
        _ => None,
    }
}

/// True for `.a` and `A.b`: a value of an `enum`, or what a type has of its own,
/// which may be computed. Either is used by its name alone.
fn refers(expr: &Expr) -> bool {
    match &expr.node {
        // What is damaged may name nothing, as `..` does.
        Node::Name(name) => name.starts_with('.') && name.contains(|sign| sign != '.'),
        Node::Member(base, name, _) => base.path().is_some_and(|path| is_class(&path)) && !name.starts_with(char::is_uppercase),
        _ => false,
    }
}

/// What a path reads: nothing for `.a` and for `A().b`, where no name holds the
/// object.
fn read(path: &str) -> Option<String> {
    (!path.starts_with('.') && !path.contains('(')).then(|| atom(path))
}

/// The path that is called: `A().b` for a member of what has just been made.
fn callee_path(callee: &Expr) -> Option<String> {
    callee.path().or_else(|| match &callee.node {
        Node::Member(base, name, _) => made(base).map(|class| format!("{class}().{name}")),
        _ => None,
    })
}

/// The path that the calls before a dot start from: `a` for `a.b().c(d)`.
fn origin(callee: &Expr) -> Cow<'static, str> {
    let mut at = callee;
    loop {
        at = match &at.node {
            Node::Member(base, ..) => match base.path() {
                Some(path) => return read(&path).map_or(Cow::Borrowed("0"), Cow::Owned),
                None => base,
            },
            Node::Call(base, _) | Node::Index(base, _) | Node::Instance(base, _) => base,
            _ => return Cow::Borrowed("0"),
        };
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer {
            sink,
            types: BTreeMap::new(),
            owners: Vec::new(),
            routine_depth: 0,
            handed: None,
            buf: String::with_capacity(64),
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        if let Some(known) = self.types.get_mut(name) {
            if known.as_deref() != Some(class.as_str()) {
                *known = None;
            }
            return;
        }
        self.types.insert(name.to_string(), Some(class));
    }

    /// Record a public top-level variable's type under `"top <name>"` so importing
    /// files can resolve member calls on exported globals (e.g. `find.byType`).
    fn typed_top(&mut self, name: &str, class: Option<&str>) {
        let Some(class) = class else { return };
        if self.owners.is_empty() && self.routine_depth == 0 && !name.starts_with('_') {
            let mut key = std::mem::take(&mut self.buf);
            key.clear();
            let _ = write!(key, "top {name}");
            self.typed(&key, Some(class.to_string()));
            self.buf = key;
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.statement(arm)),
            Node::Try(parts) => self.attempt(parts, |writer, body| writer.statement(body)),
            Node::While(test, body) => {
                self.statement(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => self.hand_on(value.as_deref(), expr.line),
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Routine(routine) if routine.name.is_some() => {
                self.define(routine.name.clone().unwrap_or_default(), routine, expr, routine.silent);
            }
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                let imports = modules.iter().map(|Module { path, alias, name, open, shown }| {
                    // Only what is handed on has no name.
                    let file = path.rsplit('/').next().unwrap_or_default();
                    let hidden = *open && !name.is_empty();
                    let kind = if hidden {
                        IMPORT_HIDE
                    } else if *open {
                        IMPORT_STAR
                    } else {
                        IMPORT_MODULE
                    };
                    let alias = if *open && alias.is_empty() && !shown { file.to_string() } else { alias.clone() };
                    Import { line: expr.line, module: path.clone(), name: name.clone(), alias, kind }
                });
                self.sink.facts().imports.extend(imports);
            }
            Node::Declared(of, name) => {
                let ty = of.as_deref().and_then(Expr::path);
                if let Some(fn_name) = name.strip_prefix("returns ") {
                    if self.routine_depth == 0 {
                        if let Some(class) = self.owners.last().filter(|c| !c.is_empty()) {
                            let mut key = std::mem::take(&mut self.buf);
                            key.clear();
                            let _ = write!(key, "returns {class}.{fn_name}");
                            self.typed(&key, ty);
                            self.buf = key;
                        } else {
                            self.typed(name, ty);
                        }
                    }
                } else {
                    self.typed_top(name, ty.as_deref());
                    self.typed(name, ty);
                }
            }
            Node::Case(_) => {}
            _ => self.plain(expr),
        }
    }

    /// `return value`
    fn hand_on(&mut self, value: Option<&Expr>, line: u32) {
        let value: Cow<'static, str> = match value {
            Some(value) => Cow::Owned(self.merge(value)),
            None => Cow::Borrowed("0"),
        };
        match &mut self.handed {
            Some(handed) if value != "0" => handed.push(value.into_owned()),
            Some(_) => {}
            None => {
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{line},{value}]");
                self.sink.event(&self.buf);
            }
        }
    }

    /// The one value a function or a closure holds is what it results in.
    fn last(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => {
                if let Some((last, items)) = items.split_last() {
                    items.iter().for_each(|item| self.statement(item));
                    self.last(last);
                }
            }
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.last(arm)),
            Node::Try(parts) => self.attempt(parts, |writer, body| writer.last(body)),
            Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..) | Node::Instance(..) => {
                self.hand_on(Some(expr), expr.line);
            }
            Node::Routine(routine) if routine.name.is_none() => self.hand_on(Some(expr), expr.line),
            _ => self.statement(expr),
        }
    }

    fn plain(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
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
        // `[var a] || {"b": var a}` binds `a` once.
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        let mut wrote = false;
        for (at, name) in names.iter().enumerate() {
            if names[..at].contains(name) {
                continue;
            }
            if wrote {
                self.buf.push(',');
            }
            self.buf.push_str(&quoted(name));
            wrote = true;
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
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(_) | Node::Member(..) if refers(expr) => self.called(expr, &[], atoms),
            Node::Name(name) => atoms.extend(read(name)),
            Node::Declared(of, name) => {
                self.typed(name, of.as_deref().and_then(Expr::path));
                atoms.push(atom(name));
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.extend(read(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, atoms),
            // A subscript picks an element, so it is not the value read; the
            // calls in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(key, value) => {
                if !matches!(key.node, Node::Declared(..)) {
                    self.calls_in(key, atoms);
                }
                self.value(value, atoms);
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr, target, value, *reads);
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                atoms.extend(names.iter().filter_map(|name| read(name)));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, "0", expr.line, atoms),
            // What a `switch` hands on is what its arms end in.
            Node::Body(_) | Node::Branch(_) | Node::Try(_) => {
                let around = self.handed.replace(Vec::new());
                self.last(expr);
                atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
            }
            // `a..b()..c = d` is `a`.
            Node::Instance(base, done) => {
                self.value(base, atoms);
                done.iter().for_each(|step| self.statement(step));
            }
            Node::Routine(_) | Node::Type(_) => self.statement(expr),
            Node::While(..) | Node::Return(_) | Node::Import(_) => self.statement(expr),
        }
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

    fn attempt(&mut self, parts: &Try, read: impl Fn(&mut Self, &Expr)) {
        self.sink.event("[\"b\"]");
        read(self, &parts.body);
        for (name, handler) in &parts.handlers {
            self.sink.event("[\"e\"]");
            if let Some(name) = name {
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            read(self, handler);
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    /// A type holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let bases = of.bases.iter().filter_map(Expr::path).collect();
        let around = self.handed.take();
        let name = of.name.clone().unwrap_or_default();
        self.sink.contain(name.clone(), bases, expr.line);
        self.expose(&name);
        self.owners.push(name);
        for item in &of.body {
            self.statement(item);
            self.field(item);
        }
        self.owners.pop();
        self.sink.close(expr.end);
        self.handed = around;
    }

    /// `self.name` (and `Class.name` for cross-file field chains) is the field that `name` declares.
    fn field(&mut self, item: &Expr) {
        let (field, value) = match &item.node {
            Node::Body(items) => return items.iter().for_each(|item| self.field(item)),
            Node::Assign(field, value, _) => (&**field, made(value)),
            _ => (item, None),
        };
        if let Node::Declared(of, name) = &field.node {
            if name.starts_with("returns ") {
                return;
            }
            let Some(ty) = of.as_deref().map_or(value, Expr::path) else { return };
            let mut key = std::mem::take(&mut self.buf);
            key.clear();
            let _ = write!(key, "self.{name}");
            self.typed(&key, Some(ty.clone()));
            if let Some(class) = self.owners.last().filter(|c| !c.is_empty()) {
                key.clear();
                let _ = write!(key, "{class}.{name}");
                self.typed(&key, Some(ty));
            }
            self.buf = key;
        }
    }

    /// Only what starts with `_`, or stands in a type that does, is private.
    fn expose(&mut self, name: &str) {
        let hidden = name.starts_with('_') || self.class().starts_with('_');
        if let Some(symbol) = self.sink.facts().symbols.last_mut().filter(|_| !hidden) {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, name: String, routine: &Routine, expr: &Expr, silent: bool) {
        let around = self.handed.take();
        let owner = self.sink.owner();
        // The body of a constructor whose parameters stand after the type.
        let name = if name == "this" { self.class().to_string() } else { name };
        self.sink.open_in(name.clone(), owner, params_of(routine), expr.line);
        self.expose(&name);
        self.routine_depth += 1;
        self.params(&routine.params);
        self.run(&routine.body, silent);
        self.routine_depth -= 1;
        self.sink.close(expr.end);
        self.handed = around;
    }

    /// The type around what is read.
    fn class(&self) -> &str {
        self.owners.last().map_or("", String::as_str)
    }

    fn run(&mut self, body: &[Expr], silent: bool) {
        match body {
            [only] if !silent => self.last(only),
            _ => body.iter().for_each(|item| self.statement(item)),
        }
    }

    /// What parameters are declared as, and hold when nothing is passed.
    fn params(&mut self, params: &[Expr]) {
        for param in params {
            match &param.node {
                Node::Declared(of, name) => self.typed(name, of.as_deref().and_then(Expr::path)),
                Node::Assign(target, value, _) => {
                    self.statement(target);
                    let value = self.merge(value);
                    let mut names = Vec::new();
                    target.names(&mut names);
                    if value != "0" {
                        self.bind(&names, &value, param.line, true);
                    }
                }
                _ => {}
            }
        }
    }

    /// A closure, where it is written. `from` is what it is handed.
    fn closure(&mut self, routine: &Routine, from: &str, line: u32, atoms: &mut Vec<String>) {
        let alone = is_value(&routine.body);
        if !alone {
            self.sink.event("[\"b\"]");
        }
        let names = params_of(routine);
        if !names.is_empty() {
            self.bind(&names, from, line, false);
        }
        self.params(&routine.params);
        let around = self.handed.replace(Vec::new());
        self.run(&routine.body, routine.silent);
        atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
        if !alone {
            self.sink.event("[\"j\"]");
        }
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line): (String, Cow<'static, str>, u32) = match &callee.node {
            // `this(a)`: another constructor of the type.
            Node::Name(name) if name == "self" => (self.class().to_string(), Cow::Borrowed("0"), callee.line),
            Node::Name(name) => (name.trim_start_matches('.').to_string(), Cow::Borrowed("0"), callee.line),
            Node::Member(base, name, line) => (
                callee_path(callee).unwrap_or_else(|| format!(".{name}")),
                Cow::Owned(self.merge(base)),
                *line,
            ),
            _ => (String::new(), Cow::Borrowed(""), callee.line),
        };
        // `f(x)(y)`: what is called has no name to follow.
        if path.is_empty() {
            self.value(callee, atoms);
            args.iter().for_each(|arg| self.value(arg, atoms));
            return;
        }
        let index = self.sink.call(path, line);
        let from = origin(callee);
        let mut buf = String::with_capacity(18 + receiver.len() + args.len() * 12);
        let _ = write!(buf, "[\"c\",{index},{receiver},[");
        for (at, arg) in args.iter().enumerate() {
            if at > 0 {
                buf.push(',');
            }
            let value = self.argument(arg, &from);
            buf.push_str(&value);
        }
        buf.push_str("]]");
        atoms.push(buf);
    }

    /// `value`, `name: value`, `() { ... }`
    fn argument(&mut self, arg: &Expr, from: &str) -> String {
        match &arg.node {
            Node::Pair(key, value) => match &key.node {
                Node::Declared(_, name) => {
                    let value = self.argument(value, from);
                    format!("[\"k\",{},{value}]", quoted(name))
                }
                _ => self.merge(arg),
            },
            Node::Routine(routine) if routine.name.is_none() => {
                let mut atoms = Vec::new();
                self.closure(routine, from, arg.line, &mut atoms);
                merged(atoms)
            }
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        if let Some((name, routine)) = defined(target, value) {
            return self.define(name, routine, expr, routine.silent);
        }
        let made = made(value);
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
        if let Node::Declared(None, name) = &target.node {
            self.typed_top(name, made.as_deref());
            self.typed(name, made);
        }
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) if path.starts_with('.') || path.contains('(') => *weak = true,
            (_, Some(path)) => names.push(path),
            (Node::Declared(of, name), _) => {
                let ty = of.as_deref().and_then(Expr::path);
                self.typed_top(name, ty.as_deref());
                self.typed(name, ty);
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
