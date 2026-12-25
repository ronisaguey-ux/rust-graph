//! What a Visual Basic program records: one writer for both readers.

use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use super::vbnet_tree::{Expr, Node, Routine, Try, Type};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::{BTreeMap, HashMap};

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each variable that is declared with one: none if it is not
    /// the same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The variables of the types and the routines around, and whether one can
    /// be called: `a(1)` is an element of any other.
    scopes: Vec<HashMap<String, bool>>,
    /// What each `With` around is about, if that has a name.
    subjects: Vec<Option<String>>,
    /// The name of the function being read, and whether it is stored into: that
    /// is what the function results in.
    result: (String, bool),
}

/// True for a word that turns its first argument into another type.
fn converts(name: &str) -> bool {
    matches!(
        name,
        "ctype" | "directcast" | "trycast" | "cbool" | "cbyte" | "cchar" | "cdate" | "cdbl" | "cdec" | "cint" | "clng" | "cobj"
            | "csbyte" | "cshort" | "csng" | "cstr" | "cuint" | "culng" | "cushort" | "gettype"
    )
}

/// True for the name of a type whose values are called.
fn is_delegate(class: &str) -> bool {
    let class = class.rsplit('.').next().unwrap_or_default();
    matches!(class, "action" | "func" | "predicate" | "comparison" | "converter")
        || ["handler", "delegate", "callback"].iter().any(|end| class.ends_with(end))
}

/// The type of a value that says it.
fn class_of(value: &Expr) -> Option<String> {
    match &value.node {
        Node::New(class, _) => class.as_ref()?.path(),
        Node::Filled(made, _) => class_of(made),
        Node::Routine(_) => Some("func".to_string()),
        _ => None,
    }
}

/// What a declaration names, its type and whether it is an array.
fn variable(target: &Expr) -> Option<(String, Option<String>, bool)> {
    match &target.node {
        Node::Name(name) => Some((name.clone(), None, false)),
        Node::Call(base, _) | Node::Array(base, _) => variable(base).map(|(name, class, _)| (name, class, true)),
        Node::Typed(inner, of) => {
            let (name, _, array) = variable(inner)?;
            Some((name, of.path(), array || matches!(of.node, Node::Array(..))))
        }
        Node::Assign(target, value, _) => {
            let (name, class, array) = variable(target)?;
            Some((name, class.or_else(|| class_of(value)), array))
        }
        _ => None,
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer {
            sink,
            types: BTreeMap::new(),
            scopes: vec![HashMap::new()],
            subjects: Vec::new(),
            result: (String::new(), false),
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: String, class: &str) {
        let class = class.rsplit('.').next().unwrap_or_default();
        let known = self.types.entry(name).or_insert_with(|| Some(class.to_string()));
        if known.as_deref() != Some(class) {
            *known = None;
        }
    }

    /// Notes the variable that a declaration or a parameter names. One of a
    /// type is also reached as `Me.a`.
    fn note(&mut self, target: &Expr, field: bool) {
        let Some((name, class, array)) = variable(target) else { return };
        let called = !array && class.as_deref().is_some_and(is_delegate);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.clone(), called);
        }
        if let Some(class) = class.filter(|_| !array) {
            if field {
                self.typed(format!("self.{name}"), &class);
            }
            self.typed(name, &class);
        }
    }

    /// True when brackets behind `path` pick an element.
    fn is_array(&self, path: &str) -> bool {
        let name = path.strip_prefix("self.").unwrap_or(path);
        self.scopes.iter().rev().find_map(|scope| scope.get(name)) == Some(&false)
    }

    /// `a`, `a.b`, and `.b` in a `With a`.
    fn path(&self, expr: &Expr) -> Option<String> {
        match &expr.node {
            Node::Name(name) => Some(name.clone()),
            Node::Subject => self.subjects.last()?.clone(),
            Node::Member(base, field, _) => Some(format!("{}.{field}", self.path(base)?)),
            _ => None,
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Declare(items) => {
                for item in items {
                    self.note(item, false);
                    match &item.node {
                        Node::Assign(..) => self.statement(item),
                        _ => {
                            let mut calls = Vec::new();
                            self.stored(item, &mut calls);
                            self.effect(&merged(calls), item.line);
                        }
                    }
                }
            }
            Node::Branch(arms) => self.branch(arms),
            Node::Try(parts) => self.attempt(parts),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Repeat(body, test) => {
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
                self.plain(test);
            }
            Node::With(subject, body) => {
                self.plain(subject);
                let subject = self.path(subject);
                self.subjects.push(subject);
                self.statement(body);
                self.subjects.pop();
            }
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Assign(target, value, keeps) => self.assign(expr.line, target, value, *keeps),
            Node::Routine(routine) if routine.name.is_some() => self.define(routine, expr),
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                for module in modules {
                    let kind = if module.alias.is_empty() { IMPORT_STAR } else { IMPORT_MODULE };
                    let (module, alias) = (module.path.clone(), module.alias.clone());
                    self.sink.facts().imports.push(Import { line: expr.line, module, name: String::new(), alias, kind });
                }
            }
            // A routine without arguments is called by its name alone.
            Node::Name(_) | Node::Member(..) => {
                let mut atoms = Vec::new();
                self.called(expr, &[], &mut atoms);
                self.effect(&merged(atoms), expr.line);
            }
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
            Node::Constant => {}
            Node::Name(_) | Node::Subject => atoms.extend(self.path(expr).map(|path| atom(&path))),
            Node::Merge(items) | Node::List(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match self.path(expr) {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.applied(callee, args, atoms),
            Node::Array(base, _) | Node::Typed(base, _) => self.value(base, atoms),
            Node::New(class, args) => match class.as_deref().and_then(Expr::path) {
                Some(path) => self.reach(path, expr.line, "0", args, atoms),
                None => args.iter().for_each(|arg| self.value(arg, atoms)),
            },
            Node::Filled(made, values) => {
                self.value(made, atoms);
                for value in values {
                    match &value.node {
                        Node::Assign(_, value, _) => self.value(value, atoms),
                        _ => self.value(value, atoms),
                    }
                }
            }
            Node::Named(_, value) => self.value(value, atoms),
            Node::Assign(target, value, keeps) => {
                self.assign(expr.line, target, value, *keeps);
                atoms.extend(self.path(target).map(|path| atom(&path)));
            }
            // A clause that names what it reads hands on the name.
            Node::Query(items) => items.iter().for_each(|item| self.value(item, atoms)),
            // A body of statements is a function of its own; one expression
            // belongs to the function around it.
            Node::Routine(routine) if routine.name.is_none() => match &routine.body {
                Some(body) if !matches!(body.node, Node::Body(_)) => {
                    self.scopes.push(HashMap::new());
                    routine.params.iter().for_each(|param| self.note(param, false));
                    self.value(body, atoms);
                    self.scopes.pop();
                }
                _ => self.define(routine, expr),
            },
            // One that stands in no statement it could divide.
            Node::Clause(_, inner) => inner.iter().for_each(|inner| self.value(inner, atoms)),
            Node::Body(_) | Node::Declare(_) | Node::Routine(_) | Node::Type(_) | Node::Import(_) | Node::Return(_) => {
                self.statement(expr);
            }
            Node::Branch(_) | Node::While(..) | Node::Repeat(..) | Node::With(..) | Node::Try(_) => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }
}
