//! What a Swift program records: one writer for both readers.
//!
//! A closure runs in the function around it: what it is handed comes from what
//! the function it is given to is called on, and what it results in is the value
//! that function gets. Only one that is stored under a name is a function. So is
//! a variable that is computed, and a case of an `enum`: naming one is a call.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, Sink};
use crate::json::push_string;
use crate::facts::{Import, IMPORT_MODULE, VIS_PUBLIC};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt::Write as _;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: HashMap<String, Option<String>>,
    /// The types around what is read, the innermost last.
    owners: Vec<String>,
    /// What the `return`s of the closure being read have handed on. None in a
    /// function.
    handed: Option<Vec<String>>,
    /// Scratch buffer reused for event formatting to avoid per-event heap allocations.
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

/// The names `$0`, `$1` that a closure reads what it gets by.
fn given(items: &[Expr], names: &mut Vec<String>) {
    for item in items {
        match &item.node {
            Node::Name(name) if name.starts_with('$') && !names.contains(name) => names.push(name.clone()),
            Node::Name(_) => {}
            // A closure in this one has its own.
            Node::Routine(_) => {}
            node => node.each(&mut |inner| given(std::slice::from_ref(inner), names)),
        }
    }
}

fn params_of(routine: &Routine) -> Vec<String> {
    let mut names = Vec::new();
    routine.params.iter().for_each(|param| param.names(&mut names));
    if routine.name.is_none() && names.is_empty() {
        given(&routine.body, &mut names);
        names.sort();
    }
    names
}

/// The function that `let f = { ... }` declares.
fn defined<'e>(target: &Expr, value: &'e Expr) -> Option<(String, &'e Routine)> {
    match (&target.node, &value.node) {
        (Node::Declared(_, name), Node::Routine(routine)) if routine.name.is_none() => Some((name.clone(), routine)),
        _ => None,
    }
}

/// The type of what `A(b)` makes: only a type has a capital letter.
fn made(value: &Expr) -> Option<String> {
    let Node::Call(callee, _) = &value.node else { return None };
    let path = callee.path()?;
    let last = path.rsplit('.').next().unwrap_or_default();
    last.starts_with(char::is_uppercase).then_some(path)
}

/// True for `.a` and `A.b`: a case of an `enum`, or what a type has of its own,
/// which may be computed. Either is used by its name alone.
fn refers(expr: &Expr) -> bool {
    match &expr.node {
        // What is damaged may name nothing, as `..` does.
        Node::Name(name) => name.starts_with('.') && name != ".init" && name.contains(|sign| sign != '.'),
        Node::Member(base, name, _) => {
            let class = base.path().is_some_and(|path| path.rsplit('.').next().is_some_and(|last| last.starts_with(char::is_uppercase)));
            class && !name.starts_with(char::is_uppercase)
        }
        _ => false,
    }
}

/// `Self.a` is `self.a`: both are of the type around it.
fn own(path: &str) -> Cow<'_, str> {
    match path.strip_prefix("Self") {
        Some(rest) if rest.is_empty() || rest.starts_with('.') => Cow::Owned(format!("self{rest}")),
        _ => Cow::Borrowed(path),
    }
}

/// The path that the calls before a dot start from: `a` for `a.b().c(d)`.
fn origin(callee: &Expr) -> String {
    let mut at = callee;
    loop {
        at = match &at.node {
            Node::Member(base, ..) => match base.path() {
                Some(path) if path.starts_with('.') => return "0".to_string(),
                Some(path) => return atom(&own(&path)),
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
            types: HashMap::with_capacity(32),
            owners: Vec::new(),
            handed: None,
            buf: String::with_capacity(128),
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let class = class.rsplit('.').next().unwrap_or_default();
        let class = if class == "Self" {
            match self.owners.last().filter(|owner| !owner.is_empty()) {
                Some(owner) => owner.as_str(),
                None => return,
            }
        } else {
            class
        };
        if class.is_empty() {
            return;
        }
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
                let imports = modules.iter().map(|Module { path, alias, .. }| Import {
                    line: expr.line,
                    module: path.clone(),
                    alias: alias.clone(),
                    kind: IMPORT_MODULE,
                    ..Import::default()
                });
                self.sink.facts().imports.extend(imports);
            }
            Node::Declared(of, name) => {
                if let Some(fn_name) = name.strip_prefix("returns ") {
                    let owner = self.sink.owner();
                    if owner.is_empty() {
                        self.typed(name, of.as_deref().and_then(Expr::path));
                    } else {
                        self.buf.clear();
                        let _ = write!(self.buf, "returns {owner}.{fn_name}");
                        let key = std::mem::take(&mut self.buf);
                        self.typed(&key, of.as_deref().and_then(Expr::path));
                        self.buf = key;
                    }
                } else {
                    self.typed(name, of.as_deref().and_then(Expr::path));
                }
            }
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
            Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..) => {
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
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(_) | Node::Member(..) if refers(expr) => self.called(expr, &[], atoms),
            Node::Name(name) if name.starts_with('.') => {}
            Node::Name(name) => atoms.push(atom(&own(name))),
            Node::Declared(of, name) => {
                self.typed(name, of.as_deref().and_then(Expr::path));
                atoms.push(atom(name));
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) if path.starts_with('.') => {}
                Some(path) => atoms.push(atom(&own(&path))),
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
                atoms.extend(names.iter().map(|name| atom(&own(name))));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, "0", expr.line, atoms),
            // What a `switch` hands on is what its arms end in.
            Node::Body(_) | Node::Branch(_) | Node::Try(_) => {
                let around = self.handed.replace(Vec::new());
                self.last(expr);
                atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
            }
            Node::Instance(..) | Node::Routine(_) | Node::Type(_) => self.statement(expr),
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

    /// `self.name` and `Owner.name` are the fields that `name` declares.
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
            let Some(class) = of.as_deref().map_or(value, Expr::path) else { return };
            let owner = self.owners.last().filter(|owner| !owner.is_empty()).cloned();
            self.buf.clear();
            let _ = write!(self.buf, "self.{name}");
            let self_key = std::mem::take(&mut self.buf);
            if let Some(owner) = owner {
                self.typed(&self_key, Some(class.clone()));
                self.buf = self_key;
                self.buf.clear();
                let _ = write!(self.buf, "{owner}.{name}");
                let owner_key = std::mem::take(&mut self.buf);
                self.typed(&owner_key, Some(class));
                self.buf = owner_key;
            } else {
                self.typed(&self_key, Some(class));
                self.buf = self_key;
            }
        }
    }

    fn expose(&mut self, shown: bool) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut().filter(|_| shown) {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, name: String, routine: &Routine, expr: &Expr, silent: bool) {
        let around = self.handed.take();
        let owner = self.sink.owner();
        self.sink.open_in(name, owner, params_of(routine), expr.line);
        self.expose(expr.shown);
        self.params(&routine.params);
        self.run(&routine.body, silent);
        self.sink.close(expr.end);
        self.handed = around;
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
        self.run(&routine.body, false);
        atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
        if !alone {
            self.sink.event("[\"j\"]");
        }
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            // `Self(a)` makes one of the type around it.
            Node::Name(name) if name == "Self" => {
                (self.owners.last().cloned().unwrap_or_default(), "0".to_string(), callee.line)
            }
            Node::Name(name) => (name.trim_start_matches('.').to_string(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => {
                (callee.path().map_or_else(|| format!(".{name}"), |path| own(&path).into_owned()), self.merge(base), *line)
            }
            _ => (String::new(), String::new(), callee.line),
        };
        // `f(x)(y)`: what is called has no name to follow. Nor has what
        // `.init(x)` makes.
        if path.is_empty() || matches!(&callee.node, Node::Name(name) if name == ".init") {
            self.value(callee, atoms);
            args.iter().for_each(|arg| self.value(arg, atoms));
            return;
        }
        let index = self.sink.call(path, line);
        let mut from: Option<String> = None;
        let mut buf = String::with_capacity(20 + receiver.len() + args.len() * 12);
        let _ = write!(buf, "[\"c\",{index},{receiver},[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                buf.push(',');
            }
            buf.push_str(&self.argument(arg, callee, &mut from));
        }
        buf.push_str("]]");
        atoms.push(buf);
    }

    /// `value`, `name: value`, `{ ... }`
    fn argument(&mut self, arg: &Expr, callee: &Expr, from: &mut Option<String>) -> String {
        match &arg.node {
            Node::Pair(key, value) => match &key.node {
                Node::Declared(_, name) => {
                    let value = self.argument(value, callee, from);
                    let mut out = String::with_capacity(name.len() + value.len() + 10);
                    out.push_str("[\"k\",");
                    push_string(&mut out, name);
                    out.push(',');
                    out.push_str(&value);
                    out.push(']');
                    out
                }
                _ => self.merge(arg),
            },
            Node::Routine(routine) if routine.name.is_none() => {
                let from = from.get_or_insert_with(|| origin(callee)).clone();
                let mut atoms = Vec::new();
                self.closure(routine, &from, arg.line, &mut atoms);
                merged(atoms)
            }
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        if let Some((name, routine)) = defined(target, value) {
            return self.define(name, routine, expr, false);
        }
        // `if let a = a` declares what is there already.
        if let (Node::Declared(None, name), Node::Name(same)) = (&target.node, &value.node) {
            if name == same {
                return;
            }
        }
        let rhs_type = made(value).or_else(|| {
            if let Node::Call(callee, _) = &value.node {
                if let Some(path) = callee.path() {
                    let key = own(&path);
                    if let Some((head, tail)) = key.rsplit_once('.') {
                        let owner = if head == "self" {
                            self.owners.last().map(|o| o.as_str()).unwrap_or("")
                        } else if let Some(Some(t)) = self.types.get(head) {
                            t.as_str()
                        } else {
                            head
                        };
                        if !owner.is_empty() {
                            self.buf.clear();
                            let _ = write!(self.buf, "returns {owner}.{tail}");
                            if let Some(Some(ret)) = self.types.get(self.buf.as_str()) {
                                return Some(ret.clone());
                            }
                        }
                    } else {
                        if let Some(owner) = self.owners.last().filter(|o| !o.is_empty()) {
                            self.buf.clear();
                            let _ = write!(self.buf, "returns {owner}.{key}");
                            if let Some(Some(ret)) = self.types.get(self.buf.as_str()) {
                                return Some(ret.clone());
                            }
                        }
                        self.buf.clear();
                        let _ = write!(self.buf, "returns {key}");
                        if let Some(Some(ret)) = self.types.get(self.buf.as_str()) {
                            return Some(ret.clone());
                        }
                    }
                }
            }
            let path = value.path()?;
            let key = own(&path);
            self.types.get(key.as_ref()).and_then(|known| known.clone())
        });
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
        if let Node::Declared(None, name) = &target.node {
            self.typed(name, rhs_type);
        }
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(own(&path).into_owned()),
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
