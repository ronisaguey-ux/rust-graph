//! What a Groovy program records: one writer for both readers.
//!
//! A closure runs in the method around it: what it is handed comes from what
//! the method it is given to is called on, and what it results in is the value
//! that method gets. Only one that is stored under a name is a function.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::BTreeMap;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// What the `return`s of the closure being read have handed on. None in a
    /// method.
    handed: Option<Vec<String>>,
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

/// True when a closure that names no parameters reads the one it gets.
fn reads_it(items: &[Expr]) -> bool {
    items.iter().any(|item| match &item.node {
        Node::Name(name) => name == "it",
        Node::Routine(inner) if inner.params.is_empty() => false,
        node => {
            let mut found = false;
            node.each(&mut |inner| found = found || reads_it(std::slice::from_ref(inner)));
            found
        }
    })
}

/// The function that `def f = { ... }` or `ext.f = { ... }` declares.
fn defined<'e>(target: &Expr, value: &'e Expr) -> Option<(String, &'e Routine)> {
    let Node::Routine(routine) = &value.node else { return None };
    let name = match &target.node {
        Node::Declared(_, name) => name.clone(),
        Node::Member(base, name, _) if matches!(base.path().as_deref(), Some("ext" | "project.ext" | "rootProject.ext")) => name.clone(),
        _ => return None,
    };
    routine.name.is_none().then_some((name, routine))
}

/// The type of what `new A(b)` makes: only a type has a capital letter.
fn made(value: &Expr) -> Option<String> {
    let Node::Call(callee, _) = &value.node else { return None };
    let path = callee.path()?;
    let last = path.rsplit('.').next().unwrap_or_default();
    last.starts_with(|first: char| first.is_uppercase()).then_some(path)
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
        let mut writer = Writer { sink, types: BTreeMap::new(), handed: None };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let class = class.rsplit('.').next().unwrap_or_default();
        let known = self.types.entry(name.to_string()).or_insert_with(|| Some(class.to_string()));
        if known.as_deref() != Some(class) {
            *known = None;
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
            None => self.sink.event(&format!("[\"r\",{line},{value}]")),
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
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
        self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", names.join(","), u8::from(weak)));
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
            Node::Constant | Node::Case(_) => {}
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

    /// `name: value` reads no `name`, `(name): value` does.
    fn key(&mut self, key: &Expr, atoms: &mut Vec<String>) {
        if !matches!(key.node, Node::Declared(..)) {
            self.calls_in(key, atoms);
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

}
