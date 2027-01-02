//! What a Solidity program records: one writer for both readers.
//!
//! A `struct`, an `enum`, an `event` and an `error` are types without functions:
//! `emit A(b)` and `revert A(b)` make one. A modifier is called by each function
//! it stands on, as are the constructors of the bases.

use super::d_tree::{Expr, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::BTreeMap;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// Function-scoped `(fn_key, var_name) -> Option<type>` so a parameter or
    /// local variable with different types in different functions is not lost
    /// when the file-wide entry collides.
    scoped_types: BTreeMap<(String, String), Option<String>>,
    /// Declared single return types: `"returns <Owner>.<fn>"` or `"returns <fn>"`.
    returns: BTreeMap<String, Option<String>>,
    /// Key of the enclosing function (`Owner.fn` or `fn`), when inside one.
    current_fn: Option<String>,
}

/// The path of a base: `A` for `A(b)`.
fn base(expr: &Expr) -> Option<String> {
    match &expr.node {
        Node::Call(callee, _) => callee.path(),
        _ => expr.path(),
    }
}

/// The dotted path of `base.name`, looking through any `[index]` on `base`:
/// `tokens[i].transfer` -> `Some("tokens.transfer")`.
fn indexed_path(base: &Expr, name: &str) -> Option<String> {
    let mut cur = base;
    let mut saw_index = false;
    while let Node::Index(inner, _) = &cur.node {
        cur = inner;
        saw_index = true;
    }
    if !saw_index {
        return None;
    }
    cur.path().map(|p| format!("{p}.{name}"))
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer {
            sink,
            types: BTreeMap::new(),
            scoped_types: BTreeMap::new(),
            returns: BTreeMap::new(),
            current_fn: None,
        };
        writer.statement(program);
        let Writer { sink, types, scoped_types, returns, .. } = writer;
        let vars = &mut sink.facts().vars;
        vars.reserve(types.len() + returns.len());
        for (name, class) in &types {
            if let Some(class) = class {
                vars.push((name.clone(), class.clone()));
            }
        }
        for (key, class) in returns {
            if let Some(class) = class {
                vars.push((key, class));
            }
        }
        for ((fn_key, name), class) in scoped_types {
            if let Some(class) = class {
                if matches!(types.get(&name), Some(None)) {
                    vars.push((format!("local {fn_key} {name}"), class));
                }
            }
        }
    }

    fn record_return(&mut self, of: Option<&Expr>) {
        let Some(fn_key) = &self.current_fn else { return };
        let class = of.and_then(Expr::path);
        let key = format!("returns {fn_key}");
        if let Some(known) = self.returns.get_mut(&key) {
            if known.as_deref() != class.as_deref() {
                *known = None;
            }
        } else {
            self.returns.insert(key, class);
        }
    }

    fn typed(&mut self, name: &str, of: Option<&Expr>) {
        let class = of.and_then(Expr::path);
        let class_ref = class.as_deref();
        if let Some(known) = self.types.get_mut(name) {
            if known.as_deref() != class_ref {
                *known = None;
            }
        } else {
            self.types.insert(name.to_string(), class.clone());
        }
        if let Some(fn_key) = &self.current_fn {
            if !name.starts_with("using ") {
                let key = (fn_key.clone(), name.to_string());
                if let Some(known) = self.scoped_types.get_mut(&key) {
                    if known.as_deref() != class_ref {
                        *known = None;
                    }
                } else {
                    self.scoped_types.insert(key, class);
                }
            }
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms),
            Node::Try(parts) => self.attempt(parts),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Assign(target, value, reads) => self.assign(expr.line, target, value, *reads),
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
            Node::Declared(of, name) => {
                if name == "return" {
                    self.record_return(of.as_deref());
                } else if !name.is_empty() {
                    self.typed(name, of.as_deref());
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
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        use std::fmt::Write;
        let mut out = String::with_capacity(24 + value.len() + names.len() * 12);
        let _ = write!(out, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            out.push_str(&quoted(name));
        }
        let _ = write!(out, "],{value},{}]", u8::from(weak));
        self.sink.event(&out);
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
                if !name.is_empty() {
                    self.typed(name, of.as_deref());
                    atoms.push(atom(name));
                }
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, atoms),
            Node::Instance(base, options) => {
                self.value(base, atoms);
                options.iter().for_each(|option| self.value(option, atoms));
            }
            // A subscript picks an element, so it is not the value read; the
            // calls in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(_, value) => self.value(value, atoms),
            Node::Assign(target, value, reads) => {
                self.assign(expr.line, target, value, *reads);
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            _ => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)]) {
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
            self.statement(arm);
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
        self.sink.event("[\"j\"]");
    }

    /// A type holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        // Of two bases that have a function the last one's is meant.
        let bases = of.bases.iter().rev().filter_map(base).collect();
        for base in &of.bases {
            if matches!(base.node, Node::Call(..)) {
                self.plain(base);
            }
        }
        if let Some(name) = &of.name {
            self.sink.contain(name.clone(), bases, expr.line);
            self.expose();
        }
        of.body.iter().for_each(|item| self.statement(item));
        if of.name.is_some() {
            self.sink.close(expr.end);
        }
    }

    /// Other files can use what was just opened.
    fn expose(&mut self) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, routine: &Routine, expr: &Expr) {
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        names.retain(|name| !name.is_empty());
        let owner = self.sink.owner();
        let fn_name = routine.name.clone().unwrap_or_default();
        let fn_key = if owner.is_empty() { fn_name.clone() } else { format!("{owner}.{fn_name}") };
        self.sink.open_in(fn_name, owner, names, expr.line);
        if expr.shown {
            self.expose();
        }
        let prev_fn = self.current_fn.replace(fn_key);
        routine.params.iter().chain(&routine.body).for_each(|item| self.statement(item));
        self.current_fn = prev_fn;
        self.sink.close(expr.end);
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => (
                callee.path().or_else(|| indexed_path(base, name)).unwrap_or_else(|| format!(".{name}")),
                self.merge(base),
                *line,
            ),
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        use std::fmt::Write;
        let mut out = String::with_capacity(16 + receiver.len() + args.len() * 12);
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

    /// `value`, `name: value`
    fn argument(&mut self, arg: &Expr) -> String {
        match &arg.node {
            Node::Pair(key, value) => match &key.node {
                Node::Declared(_, name) => {
                    let value = self.merge(value);
                    format!("[\"k\",{},{value}]", quoted(name))
                }
                _ => self.merge(arg),
            },
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, line: u32, target: &Expr, value: &Expr, reads: bool) {
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), line);
        self.bind(&names, &value, line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(path),
            (Node::Declared(of, name), _) => {
                if !name.is_empty() {
                    self.typed(name, of.as_deref());
                    names.push(name.clone());
                }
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
