//! What a PHP program records: one writer for both readers.
//!
//! A closure is a function of its own, with the name of what it is stored in. A
//! `fn` that is stored nowhere is a value of the function around it.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::dart_tree::is_class;
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The types around what is read, the innermost last.
    owners: Vec<String>,
    /// Per-routine local variable types, so `$this->prop = $param` propagates
    /// the parameter's class without leaking across unrelated methods.
    locals: Vec<HashMap<String, Option<String>>>,
    /// Per-routine inferred return class stack: `None` = no return seen yet,
    /// `Some(Some(c))` = unanimous class (or `"self"`), `Some(None)` = undecided.
    returns: Vec<Option<Option<String>>>,
    /// Reusable scratch buffer for key and event formatting.
    buf: String,
}

/// The class of what `new A(b)` makes.
fn made(value: &Expr) -> Option<String> {
    match &value.node {
        Node::Call(callee, _) => callee.path().filter(|path| path == "self" || is_class(path)),
        _ => None,
    }
}

/// The path that is called: `A().b` for a member of what has just been made.
fn callee_path(callee: &Expr) -> Option<String> {
    callee.path().or_else(|| match &callee.node {
        Node::Member(base, name, _) => made(base).map(|class| format!("{class}().{name}")),
        _ => None,
    })
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer {
            sink,
            types: BTreeMap::new(),
            owners: Vec::new(),
            locals: Vec::new(),
            returns: Vec::new(),
            buf: String::with_capacity(64),
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    /// The type around what is read.
    fn class(&self) -> Option<String> {
        self.owners.last().cloned()
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let class = if class.as_deref() == Some("self") { self.class() } else { class };
        let Some(class) = class else { return };
        self.record_type(name, class);
    }

    fn record_type(&mut self, name: &str, class: String) {
        if let Some(known) = self.types.get_mut(name) {
            if known.as_ref() != Some(&class) {
                *known = None;
            }
        } else {
            self.types.insert(name.to_string(), Some(class));
        }
    }

    /// Records both `self.<prop>` (for same-file lookups) and `<Owner>.<prop>`
    /// (for cross-file inherited property lookups).
    fn typed_prop(&mut self, prop: &str, class: Option<String>) {
        let class = if class.as_deref() == Some("self") { self.class() } else { class };
        let Some(class) = class else { return };
        let mut key = std::mem::take(&mut self.buf);
        key.clear();
        let _ = write!(key, "self.{prop}");
        self.record_type(&key, class.clone());
        if let Some(owner) = self.owners.last().filter(|o| !o.is_empty()) {
            key.clear();
            let _ = write!(key, "{owner}.{prop}");
            self.record_type(&key, class);
        }
        self.buf = key;
    }

    /// Records `returns <Owner>.<fn_name>` or `returns <fn_name>`, preserving
    /// `"self"` verbatim so fluent/static methods retain the receiver subclass.
    fn record_return_type(&mut self, fn_name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let owner = self.owners.last().filter(|o| !o.is_empty());
        if class == "self" && owner.is_none() {
            return;
        }
        let mut key = std::mem::take(&mut self.buf);
        key.clear();
        if let Some(owner) = owner {
            let _ = write!(key, "returns {owner}.{fn_name}");
        } else {
            let _ = write!(key, "returns {fn_name}");
        }
        self.record_type(&key, class);
        self.buf = key;
    }

    fn set_local(&mut self, name: &str, class: Option<String>) {
        if self.locals.is_empty() {
            return;
        }
        let class = if class.as_deref() == Some("self") { self.class() } else { class };
        let Some(scope) = self.locals.last_mut() else { return };
        if let Some(slot) = scope.get_mut(name) {
            *slot = class;
        } else {
            scope.insert(name.to_string(), class);
        }
    }

    /// The known class of `value`: `new A(...)`, `$this`, a typed local/param
    /// in the current routine, a typed property `$this->prop`, or a same-file
    /// call with a known return type.
    fn expr_class(&self, value: &Expr) -> Option<String> {
        if let Some(class) = made(value) {
            return if class == "self" { self.class() } else { Some(class) };
        }
        if let Node::Assign(_, inner, false) = &value.node {
            return self.expr_class(inner);
        }
        if let Node::Call(callee, _) = &value.node {
            if let Some(path) = callee.path() {
                let ret = if let Some(method) = path.strip_prefix("self.") {
                    let owner = self.owners.last().filter(|o| !o.is_empty())?;
                    self.types.get(&format!("returns {owner}.{method}")).and_then(|c| c.clone())
                } else {
                    self.types.get(&format!("returns {path}")).and_then(|c| c.clone())
                };
                if let Some(ret) = ret {
                    return if ret == "self" {
                        if path.starts_with("self.") {
                            self.class()
                        } else {
                            path.rsplit_once('.').map(|(o, _)| o.to_string()).or_else(|| self.class())
                        }
                    } else {
                        Some(ret)
                    };
                }
            }
            return None;
        }
        let path = value.path()?;
        if path == "self" {
            return self.class();
        }
        if path.starts_with("self.") {
            return self.types.get(&path).and_then(|c| c.clone());
        }
        if let Some(scope) = self.locals.last() {
            return scope.get(&path).and_then(|c| c.clone());
        }
        self.types.get(&path).and_then(|c| c.clone())
    }

    /// Class produced by a `return value;` expression, keeping `"self"` for
    /// `return $this;` and `return new self/static(...)` so fluent methods
    /// preserve the receiver's subclass across inheritance and traits.
    fn return_expr_class(&self, value: &Expr) -> Option<String> {
        if let Some(class) = made(value) {
            if class == "self" {
                return self.owners.last().filter(|o| !o.is_empty()).map(|_| "self".to_string());
            }
            return Some(class);
        }
        if let Node::Name(name) = &value.node {
            if name == "self" {
                return self.owners.last().filter(|o| !o.is_empty()).map(|_| "self".to_string());
            }
        }
        self.expr_class(value)
    }

    fn note_return(&mut self, value: Option<&Expr>) {
        if self.returns.is_empty() {
            return;
        }
        if matches!(self.returns.last(), Some(Some(None))) {
            return;
        }
        let Some(value) = value else {
            if let Some(slot) = self.returns.last_mut() {
                *slot = Some(None);
            }
            return;
        };
        if matches!(&value.node, Node::Name(name) if name.eq_ignore_ascii_case("null")) {
            return;
        }
        let cls = self.return_expr_class(value);
        if let Some(slot) = self.returns.last_mut() {
            match (slot.as_ref(), cls) {
                (None, Some(c)) => *slot = Some(Some(c)),
                (Some(Some(prev)), Some(c)) if prev == &c => {}
                _ => *slot = Some(None),
            }
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.statement(arm)),
            Node::Try(parts) => self.attempt(parts),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => {
                self.note_return(value.as_deref());
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Assign(target, value, reads) => drop(self.assign(expr, target, value, *reads)),
            Node::Routine(routine) => self.define(routine.name.clone(), routine, expr),
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                let imports = modules.iter().map(|Module { path, alias, name, open, .. }| Import {
                    line: expr.line,
                    module: path.clone(),
                    name: name.clone(),
                    alias: alias.clone(),
                    kind: if *open { IMPORT_STAR } else { IMPORT_MODULE },
                });
                self.sink.facts().imports.extend(imports);
            }
            Node::Declared(of, name) => {
                let ty = of.as_deref().and_then(Expr::path);
                if let Some(fn_name) = name.strip_prefix("returns ") {
                    if self.locals.is_empty() {
                        self.record_return_type(fn_name, ty);
                    }
                } else {
                    self.typed(name, ty);
                }
            }
            Node::Case(_) => {}
            _ => self.plain(expr),
        }
    }

    fn plain(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            let mut buf = std::mem::take(&mut self.buf);
            buf.clear();
            let _ = write!(buf, "[\"x\",{line},{value}]");
            self.sink.event(&buf);
            self.buf = buf;
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            self.effect(value, line);
            return;
        }
        let mut buf = std::mem::take(&mut self.buf);
        buf.clear();
        let _ = write!(buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                buf.push(',');
            }
            buf.push_str(&quoted(name));
        }
        let _ = write!(buf, "],{value},{}]", u8::from(weak));
        self.sink.event(&buf);
        self.buf = buf;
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
            Node::Name(name) => atoms.push(atom(name)),
            Node::Declared(of, name) => {
                self.typed(name, of.as_deref().and_then(Expr::path));
                atoms.push(atom(name));
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) | Node::Instance(base, _) => match expr.path() {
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
                if !matches!(key.node, Node::Declared(..)) {
                    self.calls_in(key, atoms);
                }
                self.value(value, atoms);
            }
            Node::Assign(target, value, reads) => {
                let names = self.assign(expr, target, value, *reads);
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            // What a `match` hands on is what its arms do.
            Node::Body(items) => {
                if let Some((last, items)) = items.split_last() {
                    items.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
            }
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.value(arm, atoms)),
            Node::Routine(routine) if routine.name.is_none() && !routine.silent => {
                self.params(&routine.params);
                routine.body.iter().for_each(|item| self.value(item, atoms));
            }
            Node::Routine(_) | Node::Type(_) | Node::Import(_) | Node::Try(_) | Node::While(..) | Node::Return(_) => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        if matches!(expr.node, Node::Constant | Node::Text(_) | Node::Case(_) | Node::Name(_) | Node::Declared(..)) {
            return;
        }
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)], mut read: impl FnMut(&mut Self, &Expr)) {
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

    fn attempt(&mut self, parts: &Try) {
        self.sink.event("[\"b\"]");
        self.statement(&parts.body);
        for (name, handler) in &parts.handlers {
            self.sink.event("[\"e\"]");
            if let Some(name) = name {
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            self.statement(handler);
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    /// A type holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let mut bases: Vec<String> = of.bases.iter().filter_map(Expr::path).collect();
        let mut items = Vec::new();
        for item in &of.body {
            match &item.node {
                Node::Import(traits) => bases.extend(traits.iter().map(|of| of.path.clone())),
                _ => items.push(item),
            }
        }
        let name = of.name.clone().unwrap_or_default();
        self.sink.contain(name.clone(), bases, expr.line);
        self.expose(true);
        self.owners.push(name);
        for item in &items {
            self.field(item);
        }
        for item in items {
            self.statement(item);
        }
        self.owners.pop();
        self.sink.close(expr.end);
    }

    /// `self.name` is the field that `name` declares.
    fn field(&mut self, item: &Expr) {
        let field = match &item.node {
            Node::Body(items) => return items.iter().for_each(|item| self.field(item)),
            Node::Assign(field, ..) => field,
            _ => item,
        };
        if let Node::Declared(Some(of), name) = &field.node {
            if !name.starts_with("returns ") {
                self.typed_prop(name, of.path());
            }
        }
    }

    /// Other files can use what was just opened.
    fn expose(&mut self, shown: bool) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut().filter(|_| shown) {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, name: Option<String>, routine: &Routine, expr: &Expr) {
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        let is_named = routine.name.is_some();
        let owner = if is_named { self.sink.owner() } else { String::new() };
        let fn_name = name.unwrap_or_else(|| format!("<anonymous>@{}", expr.line));
        self.sink.open_in(fn_name.clone(), owner, names, expr.line);
        self.expose(expr.shown && is_named);
        let scope = if is_named {
            HashMap::new()
        } else {
            self.locals.last().cloned().unwrap_or_default()
        };
        self.locals.push(scope);
        self.returns.push(None);
        self.params(&routine.params);
        match &routine.body[..] {
            [value] if !routine.silent => {
                self.note_return(Some(value));
                let line = value.line;
                let value = self.merge(value);
                self.sink.event(&format!("[\"r\",{line},{value}]"));
            }
            body => body.iter().for_each(|item| self.statement(item)),
        }
        let inferred = self.returns.pop().flatten().flatten();
        self.locals.pop();
        if is_named && self.locals.is_empty() {
            if let Some(cls) = inferred {
                let mut key = std::mem::take(&mut self.buf);
                key.clear();
                if let Some(owner) = self.owners.last().filter(|o| !o.is_empty()) {
                    let _ = write!(key, "returns {owner}.{fn_name}");
                } else {
                    let _ = write!(key, "returns {fn_name}");
                }
                if !self.types.contains_key(&key) {
                    self.types.insert(key.clone(), Some(cls));
                }
                self.buf = key;
            }
        }
        self.sink.close(expr.end);
    }

    /// What parameters are declared as, and hold when nothing is passed. One of
    /// a constructor may be a field as well.
    fn params(&mut self, params: &[Expr]) {
        for param in params {
            let (target, default_class) = match &param.node {
                // A hook of a field that a constructor declares.
                Node::Routine(_) => {
                    self.statement(param);
                    continue;
                }
                Node::Assign(target, value, _) => {
                    let default_class = self.expr_class(value);
                    let value = self.merge(value);
                    let mut names = Vec::new();
                    target.names(&mut names);
                    if value != "0" {
                        self.bind(&names, &value, param.line, true);
                    }
                    (target.as_ref(), default_class)
                }
                _ => (param, None),
            };
            let Node::Declared(of, name) = &target.node else { continue };
            let class = of.as_deref().and_then(Expr::path).or(default_class);
            self.typed(name, class.clone());
            self.set_local(name, class.clone());
            if param.shown {
                self.typed_prop(name, class);
                let field = format!("self.{name}");
                self.bind(&[field], &atom(name), target.end, false);
            }
        }
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            // `new static`
            Node::Name(name) if name == "self" => (self.class().unwrap_or_else(|| name.clone()), "0".to_string(), callee.line),
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => {
                (callee_path(callee).unwrap_or_else(|| format!(".{name}")), self.merge(base), *line)
            }
            _ => (String::new(), String::new(), callee.line),
        };
        // `f(x)(y)`: what is called has no name to follow.
        if path.is_empty() {
            self.value(callee, atoms);
            args.iter().for_each(|arg| self.value(arg, atoms));
            return;
        }
        let index = self.sink.call(path, line);
        if args.is_empty() {
            atoms.push(format!("[\"c\",{index},{receiver},[]]"));
        } else {
            let mut out = String::with_capacity(24 + args.len() * 12);
            let _ = write!(out, "[\"c\",{index},{receiver},[");
            for (i, arg) in args.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&self.argument(arg));
            }
            out.push_str("]]");
            atoms.push(out);
        }
    }

    /// `value`, `name: value`
    fn argument(&mut self, arg: &Expr) -> String {
        match &arg.node {
            Node::Pair(name, value) => match &name.node {
                Node::Declared(_, name) => {
                    let value = self.merge(value);
                    format!("[\"k\",{},{value}]", quoted(name))
                }
                _ => self.merge(arg),
            },
            _ => self.merge(arg),
        }
    }

    /// `target = value`, and the names it stores into.
    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) -> Vec<String> {
        if let (Node::Routine(routine), Some(path)) = (&value.node, target.path()) {
            let name = path.rsplit('.').next().unwrap_or_default().to_string();
            self.define(Some(name), routine, value);
            return vec![path];
        }
        let class = if reads { None } else { self.expr_class(value) };
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
        if let Some(path) = target.path() {
            if let Some(class) = class {
                if let Some(prop) = path.strip_prefix("self.").filter(|p| !p.contains('.')) {
                    self.typed_prop(prop, Some(class));
                } else {
                    self.typed(&path, Some(class.clone()));
                    if !path.starts_with("self.") {
                        self.set_local(&path, Some(class));
                    }
                }
            } else if !reads && !path.starts_with("self.") {
                self.set_local(&path, None);
            }
        }
        names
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
