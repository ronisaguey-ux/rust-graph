//! What a Groovy program records: one writer for both readers.
//!
//! A closure runs in the method around it: what it is handed comes from what
//! the method it is given to is called on, and what it results in is the value
//! that method gets. Only one that is stored under a name is a function.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use crate::json::push_string;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write as _;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// Unambiguous declared return type of same-file methods: none when two
    /// methods with the same name declare different return types.
    returns: HashMap<String, Option<String>>,
    /// Declared field names of the enclosing class, for `this.f` <-> `f` symmetry.
    fields: BTreeSet<String>,
    /// What the `return`s of the closure being read have handed on. None in a
    /// method.
    handed: Option<Vec<String>>,
    /// Known type of implicit `it` inside a `with { ... }` or `tap { ... }` closure.
    it_type: Option<String>,
    /// Reusable scratch buffer for formatting sink events without per-event allocation.
    buf: String,
}

/// True for a closure of one value, which needs no block of its own.
fn is_value(body: &[Expr]) -> bool {
    match body {
        [] => true,
        [only] => matches!(
            only.node,
            Node::Constant | Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..) | Node::Instance(..)
        ),
        _ => false,
    }
}

/// True when a closure that names no parameters reads the one it gets.
fn reads_it(items: &[Expr]) -> bool {
    items.iter().any(|item| match &item.node {
        Node::Name(name) => name == "it",
        Node::Routine(inner) if inner.params.is_empty() => false,
        node => {
            let mut found = false;
            node.each(&mut |inner| {
                if !found {
                    found = reads_it(std::slice::from_ref(inner));
                }
            });
            found
        }
    })
}

/// The function that `def f = { ... }` or `ext.f = { ... }` declares.
fn defined<'e>(target: &Expr, mut value: &'e Expr) -> Option<(String, &'e Routine)> {
    while let Node::Instance(inner, _) = &value.node {
        value = inner;
    }
    let Node::Routine(routine) = &value.node else { return None };
    let name = match &target.node {
        Node::Declared(_, name) => name.clone(),
        Node::Member(base, name, _) if matches!(base.path().as_deref(), Some("ext" | "project.ext" | "rootProject.ext")) => name.clone(),
        _ => return None,
    };
    routine.name.is_none().then_some((name, routine))
}

/// True when `path`'s leaf name looks like a JVM type (starts with uppercase).
fn is_type_path(path: &str) -> bool {
    let last = path.rsplit('.').next().unwrap_or_default();
    last.starts_with(|first: char| first.is_uppercase())
}

/// Extract a type path from a class-argument expression (`Foo`, `a.b.Foo`, or `Foo.class`).
fn type_arg(arg: &Expr) -> Option<String> {
    let path = arg.path()?;
    let path = path.strip_suffix(".class").unwrap_or(&path);
    is_type_path(path).then(|| path.to_string())
}

/// The path that the calls before a dot start from: `a` for `a.b().c(d)`.
fn origin(callee: &Expr) -> String {
    let mut at = callee;
    loop {
        at = match &at.node {
            Node::Member(base, ..) => match base.path() {
                Some(path) => return atom(&path),
                None => base,
            },
            Node::Call(base, _) | Node::Index(base, _) => base,
            _ => return "0".to_string(),
        };
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer {
            sink,
            types: BTreeMap::new(),
            returns: HashMap::new(),
            fields: BTreeSet::new(),
            handed: None,
            it_type: None,
            buf: String::with_capacity(128),
        };
        writer.collect_returns(program);
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    /// Collect unambiguous declared return types of named methods in the file
    /// before walking bodies so forward calls to helper methods resolve too.
    fn collect_returns(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.collect_returns(item)),
            Node::Type(of) => {
                if !of.name.as_deref().is_some_and(|n| n.starts_with("<anonymous>@")) {
                    of.body.iter().for_each(|item| self.collect_returns(item));
                }
            }
            Node::Instance(inner, ty_args) => {
                if let Node::Routine(routine) = &inner.node {
                    if let Some(name) = &routine.name {
                        if let Some(ret) = ty_args.first().and_then(Expr::path) {
                            let leaf = ret.rsplit('.').next().unwrap_or_default();
                            if let Some(known) = self.returns.get_mut(name.as_str()) {
                                if known.as_deref() != Some(leaf) {
                                    *known = None;
                                }
                            } else {
                                self.returns.insert(name.clone(), Some(leaf.to_string()));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The type of `new A(b)`, `new A(b) { ... }`, `(A) x`, `x as A`,
    /// Spock `Mock(A)` / `Stub(A)` / `Spy(A)`, or a call to a same-file method
    /// with an unambiguous declared return type.
    fn expr_type(&self, value: &Expr) -> Option<String> {
        match &value.node {
            Node::Instance(inner, args) => args.first().and_then(Expr::path).or_else(|| self.expr_type(inner)),
            Node::Call(callee, args) => {
                let path = callee.path()?;
                if is_type_path(&path) {
                    if matches!(path.as_str(), "Mock" | "Stub" | "Spy") {
                        for arg in args {
                            match &arg.node {
                                Node::Pair(k, v) if matches!(&k.node, Node::Declared(_, name) if name == "type") => {
                                    if let Some(ty) = type_arg(v) {
                                        return Some(ty);
                                    }
                                }
                                _ => {
                                    if let Some(ty) = type_arg(arg) {
                                        return Some(ty);
                                    }
                                }
                            }
                        }
                        return None;
                    }
                    return Some(path);
                }
                let bare = path.strip_prefix("self.").unwrap_or(&path);
                if !bare.contains('.') {
                    return self.returns.get(bare).and_then(Clone::clone);
                }
                None
            }
            Node::Merge(items) => {
                if let Some(Expr { node: Node::Type(ty), .. }) = items.last() {
                    if ty.name.as_deref().is_some_and(|n| n.starts_with("<anonymous>@")) {
                        return ty.bases.first().and_then(Expr::path);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let class = class.rsplit('.').next().unwrap_or_default();
        if let Some(known) = self.types.get_mut(name) {
            if known.as_deref() != Some(class) {
                *known = None;
            }
        } else {
            self.types.insert(name.to_string(), Some(class.to_string()));
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.statement(arm)),
            Node::Try(parts) => self.attempt(parts, |writer, body| writer.statement(body)),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => self.hand_on(value.as_deref(), expr.line),
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Routine(routine) if routine.name.is_some() => {
                let name = routine.name.clone().unwrap_or_default();
                // A constructor results in nothing of its own.
                let silent = routine.silent || name == self.sink.owner();
                self.define(name, routine, expr, silent);
            }
            Node::Instance(inner, _) if matches!(&inner.node, Node::Routine(r) if r.name.is_some()) => {
                if let Node::Routine(routine) = &inner.node {
                    let name = routine.name.clone().unwrap_or_default();
                    let silent = routine.silent || name == self.sink.owner();
                    self.define(name, routine, expr, silent);
                }
            }
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                let imports = modules.iter().map(|Module { path, alias, open, .. }| Import {
                    line: expr.line,
                    module: path.clone(),
                    alias: alias.clone(),
                    kind: if *open { IMPORT_STAR } else { IMPORT_MODULE },
                    ..Import::default()
                });
                self.sink.facts().imports.extend(imports);
            }
            Node::Declared(of, name) => self.typed(name, of.as_deref().and_then(Expr::path)),
            Node::Case(_) => {}
            _ => self.plain(expr),
        }
    }

    /// `return value`
    fn hand_on(&mut self, value: Option<&Expr>, line: u32) {
        let value = value.map_or_else(|| "0".to_string(), |value| self.merge(value));
        match &mut self.handed {
            Some(handed) if value != "0" => handed.push(value),
            Some(_) => {}
            None => {
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{line},{value}]");
                self.sink.event(&self.buf);
            }
        }
    }

    /// What a method or a closure ends in: its last value is what it results in.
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
            Node::Instance(inner, _) if matches!(&inner.node, Node::Routine(r) if r.name.is_some()) => {
                self.statement(expr);
            }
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
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        for (idx, name) in names.iter().enumerate() {
            if idx > 0 {
                self.buf.push(',');
            }
            push_string(&mut self.buf, name);
        }
        let _ = write!(self.buf, "],{value},{}]", u8::from(weak));
        self.sink.event(&self.buf);
    }

    fn merge(&mut self, expr: &Expr) -> String {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Case(_) => return "0".to_string(),
            Node::Name(name) => return atom(name),
            _ => {}
        }
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged(atoms)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Declared(of, name) => {
                self.typed(name, of.as_deref().and_then(Expr::path));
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
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(key, value) => {
                self.key(key, atoms);
                self.value(value, atoms);
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr, target, value, *reads);
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, "0", expr.line, None, atoms),
            // What a `switch` hands on is what its arms end in.
            Node::Body(_) | Node::Branch(_) | Node::Try(_) => {
                let around = self.handed.replace(Vec::new());
                self.last(expr);
                atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
            }
            Node::Instance(inner, _) => self.value(inner, atoms),
            Node::Routine(_) | Node::Type(_) => self.statement(expr),
            Node::While(..) | Node::Return(_) | Node::Import(_) => self.statement(expr),
        }
    }

    /// `name: value` reads no `name`, `(name): value` does.
    fn key(&mut self, key: &Expr, atoms: &mut Vec<String>) {
        if !matches!(key.node, Node::Declared(..)) {
            self.calls_in(key, atoms);
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        if matches!(expr.node, Node::Constant | Node::Text(_) | Node::Case(_) | Node::Name(_)) {
            return;
        }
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
                Some(test) => self.plain(test),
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

    /// A type holds its methods; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let bases = of.bases.iter().filter_map(Expr::path).collect();
        let around = self.handed.take();
        let prev_fields = std::mem::take(&mut self.fields);
        if let Some(name) = &of.name {
            self.sink.contain(name.clone(), bases, expr.line);
            self.expose();
        }
        for item in &of.body {
            let field = match &item.node {
                Node::Assign(field, _, _) => &**field,
                _ => item,
            };
            if let Node::Declared(_, name) = &field.node {
                self.fields.insert(name.clone());
            }
        }
        for item in &of.body {
            self.statement(item);
            // `this.name` is the field.
            let (field, value) = match &item.node {
                Node::Assign(field, value, _) => (&**field, self.expr_type(value)),
                _ => (item, None),
            };
            if let Node::Declared(of, name) = &field.node {
                let ty = of.as_deref().map_or(value, Expr::path);
                if ty.is_some() {
                    self.typed(&format!("self.{name}"), ty);
                }
            }
        }
        if of.name.is_some() {
            self.sink.close(expr.end);
        }
        self.fields = prev_fields;
        self.handed = around;
    }

    /// A name is public in Groovy unless it says otherwise, and no program uses
    /// one that is not.
    fn expose(&mut self) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, name: String, routine: &Routine, expr: &Expr, silent: bool) {
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        if routine.name.is_none() && names.is_empty() && reads_it(&routine.body) {
            names.push("it".to_string());
        }
        let around = self.handed.take();
        let prev_it = self.it_type.take();
        let owner = self.sink.owner();
        self.sink.open_in(name, owner, names, expr.line);
        self.expose();
        self.params(&routine.params);
        match routine.body.split_last() {
            Some((last, items)) if !silent => {
                items.iter().for_each(|item| self.statement(item));
                self.last(last);
            }
            _ => routine.body.iter().for_each(|item| self.statement(item)),
        }
        self.sink.close(expr.end);
        self.it_type = prev_it;
        self.handed = around;
    }

    /// What parameters are declared as, and hold when nothing is passed.
    fn params(&mut self, params: &[Expr]) {
        for param in params {
            match &param.node {
                Node::Declared(of, name) => self.typed(name, of.as_deref().and_then(Expr::path)),
                Node::Assign(target, value, _) => {
                    if let Node::Declared(of, name) = &target.node {
                        self.typed(name, of.as_deref().and_then(Expr::path));
                    }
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
    fn closure(&mut self, routine: &Routine, from: &str, line: u32, it_type: Option<&str>, atoms: &mut Vec<String>) {
        let alone = is_value(&routine.body);
        if !alone {
            self.sink.event("[\"b\"]");
        }
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        let uses_implicit_it = names.is_empty();
        if uses_implicit_it && reads_it(&routine.body) {
            names.push("it".to_string());
        }
        if !names.is_empty() {
            self.bind(&names, from, line, false);
        }
        self.params(&routine.params);
        let prev_it = std::mem::replace(&mut self.it_type, if uses_implicit_it { it_type.map(str::to_string) } else { None });
        let around = self.handed.replace(Vec::new());
        if let Some((last, items)) = routine.body.split_last() {
            items.iter().for_each(|item| self.statement(item));
            self.last(last);
        }
        atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
        self.it_type = prev_it;
        if !alone {
            self.sink.event("[\"j\"]");
        }
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let mut closure_it: Option<String> = None;
        let (path, receiver, line) = match &callee.node {
            // `this(a)` in a constructor calls another one.
            Node::Name(name) if name == "self" => ("this".to_string(), "0".to_string(), callee.line),
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => {
                if matches!(name.as_str(), "with" | "tap") {
                    closure_it = self
                        .expr_type(base)
                        .or_else(|| base.path().and_then(|p| self.types.get(&p).and_then(Clone::clone)));
                }
                let path = if matches!(&base.node, Node::Instance(..)) {
                    self.expr_type(base)
                        .map(|ty| format!("{ty}.{name}"))
                        .or_else(|| callee.path())
                        .unwrap_or_else(|| format!(".{name}"))
                } else {
                    match callee.path() {
                        Some(path) => {
                            if matches!(&base.node, Node::Name(n) if n == "it") {
                                if let Some(ty) = &self.it_type {
                                    format!("{ty}.{name}")
                                } else {
                                    path
                                }
                            } else {
                                path
                            }
                        }
                        None => match self.expr_type(base) {
                            Some(ty) => format!("{ty}.{name}"),
                            None => format!(".{name}"),
                        },
                    }
                };
                (path, self.merge(base), *line)
            }
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let has_closure = args.iter().any(|arg| matches!(&arg.node, Node::Routine(r) if r.name.is_none()));
        let from = if has_closure { origin(callee) } else { String::new() };
        let mut out = String::with_capacity(24 + receiver.len() + args.len() * 12);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        for (idx, arg) in args.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            let val = self.argument(arg, &from, closure_it.as_deref());
            out.push_str(&val);
        }
        out.push_str("]]");
        atoms.push(out);
    }

    /// `value`, `name: value`, `{ ... }`
    fn argument(&mut self, arg: &Expr, from: &str, it_type: Option<&str>) -> String {
        match &arg.node {
            Node::Pair(key, value) => match &key.node {
                Node::Declared(_, name) => {
                    let value = self.merge(value);
                    format!("[\"k\",{},{value}]", quoted(name))
                }
                _ => self.merge(arg),
            },
            Node::Routine(routine) if routine.name.is_none() => {
                let mut atoms = Vec::new();
                self.closure(routine, from, arg.line, it_type, &mut atoms);
                merged(atoms)
            }
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        if let Some((name, routine)) = defined(target, value) {
            return self.define(name, routine, expr, false);
        }
        let made = self.expr_type(value);
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
        if made.is_none() {
            return;
        }
        match &target.node {
            Node::Declared(None, name) => self.typed(name, made),
            Node::Name(name) => {
                if !self.types.contains_key(name) {
                    self.typed(name, made.clone());
                }
                if self.fields.contains(name) {
                    let self_name = format!("self.{name}");
                    if !self.types.contains_key(&self_name) {
                        self.typed(&self_name, made);
                    }
                }
            }
            Node::Member(..) => {
                if let Some(path) = target.path().filter(|path| path.starts_with("self.") && path.matches('.').count() == 1) {
                    if !self.types.contains_key(&path) {
                        self.typed(&path, made.clone());
                    }
                    if let Some(bare) = path.strip_prefix("self.") {
                        if self.fields.contains(bare) && !self.types.contains_key(bare) {
                            self.typed(bare, made);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(path),
            (Node::Declared(of, name), _) => {
                self.typed(name, of.as_deref().and_then(Expr::path));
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
