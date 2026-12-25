//! What a Perl program records: one writer for both readers.
//!
//! A block that is given to a function, `map { ... } @a`, runs where it stands
//! on the values that follow it, and a `sub { ... }` that is an argument runs
//! there too. Only one that is stored under a name is a function. What a
//! function does last is what it results in.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::fortran::merged;
use super::perl_tree::{is_first, uses, GIVEN, TOPIC};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR};
use std::collections::{BTreeMap, HashSet};

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The class of each name that holds what a constructor made: none if it is
    /// not the same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The functions that are declared or imported here by name.
    known: HashSet<String>,
    /// The package around what is read.
    package: String,
    /// How many functions are around what is read.
    within: u32,
    /// What is read is in a method that names nothing it is given.
    unnamed: bool,
    /// What the block being read ends in. None in a function.
    ends: Option<Vec<String>>,
    /// What the `return`s of the closure being read have handed on. None in a
    /// function.
    handed: Option<Vec<String>>,
}

/// True for a block of one value, which needs no block of its own.
fn is_value(body: &[Expr]) -> bool {
    match body {
        [] => true,
        [only] => matches!(
            only.node,
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..)
        ),
        _ => false,
    }
}

/// Every function that is declared or imported by name.
fn functions(expr: &Expr, found: &mut HashSet<String>) {
    match &expr.node {
        Node::Routine(routine) => found.extend(routine.name.iter().cloned()),
        Node::Import(modules) => found.extend(modules.iter().filter(|module| !module.name.is_empty()).map(|module| module.name.clone())),
        _ => {}
    }
    expr.node.each(&mut |inner| functions(inner, found));
}

/// The function that `my $f = sub { ... }` and `*f = sub { ... }` declare.
fn defined<'e>(target: &Expr, value: &'e Expr) -> Option<(String, &'e Routine)> {
    match (&target.node, &value.node) {
        (Node::Declared(_, name), Node::Routine(routine)) if routine.name.is_none() => Some((name.clone(), routine)),
        _ => None,
    }
}

/// The class of what `A::B->new(c)` makes.
fn made(value: &Expr) -> Option<String> {
    let Node::Call(callee, _) = &value.node else { return None };
    let Node::Member(class, method, _) = &callee.node else { return None };
    class.path().filter(|class| method == "new" && class.starts_with(char::is_uppercase))
}

/// `$class->a` and `__PACKAGE__->a` are what `$self->a` is.
fn own(path: String) -> String {
    match path.split_once('.') {
        Some(("class" | "this" | "proto", rest)) => format!("self.{rest}"),
        _ => path,
    }
}

/// The path that the calls before a dot start from: `a` for `a.b().c(d)`.
fn origin(callee: &Expr) -> Option<String> {
    let mut at = callee;
    loop {
        at = match &at.node {
            Node::Member(base, ..) => match base.path() {
                Some(path) => return Some(path),
                None => base,
            },
            Node::Call(base, _) | Node::Index(base, _) => base,
            _ => return None,
        };
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut known = HashSet::new();
        functions(program, &mut known);
        let mut writer = Writer { sink, types: BTreeMap::new(), known, package: String::new(), within: 0, unnamed: false, ends: None, handed: None };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let known = self.types.entry(name.to_string()).or_insert_with(|| Some(class.clone()));
        if known.as_ref() != Some(&class) {
            *known = None;
        }
    }

    /// `@_` is what the function around it is given, or the program.
    fn named(&self, path: &str) -> String {
        match path {
            GIVEN if self.within == 0 => "ARGV".to_string(),
            GIVEN => "_".to_string(),
            _ => path.to_string(),
        }
    }

    fn atom(&self, path: &str) -> String {
        atom(&self.named(path))
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            // `open(...) or return`
            Node::Merge(items) if items.iter().any(|item| matches!(item.node, Node::Branch(_))) => {
                items.iter().for_each(|item| self.statement(item));
            }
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
                self.define(routine.name.clone().unwrap_or_default(), routine, expr);
            }
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => modules.iter().for_each(|module| self.import(module, expr.line)),
            Node::Declared(..) => {}
            _ => {
                let value = self.merge(expr);
                self.effect(&value, expr.line);
            }
        }
    }

    fn import(&mut self, Module { path, alias, name, open, .. }: &Module, line: u32) {
        let one = Import { line, module: path.clone(), alias: alias.clone(), name: name.clone(), kind: IMPORT_MODULE };
        let all = open.then(|| Import { kind: IMPORT_STAR, ..one.clone() });
        self.sink.facts().imports.extend([one].into_iter().chain(all));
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

    /// What a function or a block does last is what it results in.
    fn last(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => {
                if let Some((last, items)) = items.split_last() {
                    items.iter().for_each(|item| self.statement(item));
                    self.last(last);
                }
            }
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.last(arm)),
            Node::Merge(items) if items.iter().any(|item| matches!(item.node, Node::Branch(_))) => self.statement(expr),
            Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..) | Node::Instance(..) | Node::Try(_) => {
                self.result(expr);
            }
            Node::Routine(routine) if routine.name.is_none() => self.result(expr),
            _ => self.statement(expr),
        }
    }

    fn result(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        match &mut self.ends {
            _ if value == "0" => {}
            Some(ends) => ends.push(value),
            None => self.sink.event(&format!("[\"r\",{},{value}]", expr.line)),
        }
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
        let names: Vec<String> = names.iter().map(|name| quoted(&self.named(name))).collect();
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
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(name) | Node::Declared(_, name) => atoms.push(self.atom(name)),
            // `DEBUG`: a word of which nothing is known says itself.
            Node::Instance(name, _) => {
                if name.path().is_some_and(|name| self.known.contains(name.rsplit('.').next().unwrap_or_default())) {
                    self.called(name, &[], atoms);
                }
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(self.atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, atoms),
            // An index picks an element, so it is not the value read; the calls
            // in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(key, value) => {
                self.calls_in(key, atoms);
                self.value(value, atoms);
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr, target, value, *reads);
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                atoms.extend(names.iter().map(|name| self.atom(name)));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, &[], "0", expr.line, atoms),
            // `return` in an `eval` ends the `eval`.
            Node::Try(parts) => {
                let around = self.handed.replace(Vec::new());
                let ends = self.ends.replace(Vec::new());
                self.attempt(parts, |writer, body| writer.last(body));
                atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
                atoms.extend(std::mem::replace(&mut self.ends, ends).unwrap_or_default());
            }
            Node::Body(_) | Node::Branch(_) => {
                let around = self.ends.replace(Vec::new());
                self.last(expr);
                atoms.extend(std::mem::replace(&mut self.ends, around).unwrap_or_default());
            }
            Node::Routine(_) | Node::Type(_) | Node::While(..) | Node::Return(_) | Node::Import(_) => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }
}
