//! What a COBOL program records: one writer for both readers.
//!
//! A program is a function that `CALL` gives its arguments to, and its sections
//! and paragraphs are its own functions, which `PERFORM` and `GO TO` call. All
//! data is of the program, so a paragraph is given nothing.

use super::cobol_tree::CobolProgram;
use super::d_tree::{Expr, Module, Node, Routine};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_STAR};
use std::collections::{HashMap, HashSet};

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The text of each data item that no statement changes.
    fixed: HashMap<String, String>,
    /// Each data group's named fields, in declaration order.
    groups: HashMap<String, Vec<String>>,
    /// Data Division hierarchy links, which do not reach fields.
    links: HashMap<u32, Vec<String>>,
    /// The program around what is read.
    program: String,
}

/// Every name that a statement of `expr` stores into (excluding a data item's
/// own Data Division hierarchy declaration line).
fn stored(expr: &Expr, fixed: &HashMap<String, (String, u32)>, found: &mut HashSet<String>) {
    if let Node::Assign(target, ..) = &expr.node {
        each_target(target, &mut |path, _| {
            if fixed.get(&path).is_none_or(|(_, decl_line)| *decl_line != expr.line) {
                found.insert(path);
            }
        });
    }
    expr.node.each(&mut |inner| stored(inner, fixed, found));
}

/// The names in the target of an assignment, and whether each is only stored
/// into in part.
fn each_target(target: &Expr, see: &mut dyn FnMut(String, bool)) {
    match &target.node {
        Node::Merge(items) => items.iter().for_each(|item| each_target(item, see)),
        Node::Index(base, _) => each_target(base, &mut |path, _| see(path, true)),
        _ => {
            if let Some(path) = target.path() {
                see(path, false);
            }
        }
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, CobolProgram { body, fixed, groups, links }: CobolProgram) {
        let fixed = if fixed.is_empty() {
            HashMap::new()
        } else {
            let mut changed = HashSet::new();
            stored(&body, &fixed, &mut changed);
            fixed
                .into_iter()
                .filter(|(name, _)| !changed.contains(name))
                .map(|(name, (val, _))| (name, val))
                .collect()
        };
        Writer { sink, fixed, groups, links, program: String::new() }.statement(&body);
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms),
            Node::While(test, body) => {
                self.statement(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Assign(target, value, adds) => self.assign(target, value, *adds, expr.line),
            Node::Routine(routine) => self.define(routine, expr),
            Node::Import(modules) => modules.iter().for_each(|module| self.import(module, expr.line)),
            _ => {
                let value = self.merge(expr);
                self.effect(&value, expr.line);
            }
        }
    }

    fn import(&mut self, Module { path, .. }: &Module, line: u32) {
        let import = Import { line, module: path.clone(), alias: String::new(), name: String::new(), kind: IMPORT_STAR };
        self.sink.facts().imports.push(import);
    }

    fn define(&mut self, routine: &Routine, expr: &Expr) {
        let name = routine.name.clone().unwrap_or_default();
        let mut params = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut params));
        if routine.silent {
            self.sink.open_in(name, self.program.clone(), params, expr.line);
            routine.body.iter().for_each(|item| self.statement(item));
        } else {
            let around = std::mem::replace(&mut self.program, name.clone());
            self.sink.open_in(name, String::new(), params, expr.line);
            routine.body.iter().for_each(|item| self.statement(item));
            self.program = around;
        }
        self.sink.close(expr.end);
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn assign(&mut self, target: &Expr, value: &Expr, adds: bool, line: u32) {
        let value = self.merge(value);
        let (mut names, mut weak, mut calls) = (Vec::new(), adds, Vec::new());
        each_target(target, &mut |path, part| {
            names.push(quoted(&path));
            weak |= part;
            if self.links.get(&line).is_some_and(|names| names.iter().any(|name| name == &path)) {
                return;
            }
            // A move into a group changes every named field under it.
            let key = path.rsplit('.').next().unwrap_or(&path);
            if let Some(fields) = self.groups.get(&path).or_else(|| self.groups.get(key)) {
                for field in fields {
                    let name = quoted(field);
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        });
        self.calls_in(target, &mut calls);
        self.effect(&merged(calls), line);
        self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", names.join(","), u8::from(weak)));
    }

    fn merge(&mut self, expr: &Expr) -> String {
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged(atoms)
    }

    /// Reads an expression for its value: what it names, in order.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Call(callee, args) => {
                let path = match &callee.node {
                    Node::Text(text) => text.clone(),
                    _ => callee.path().map(|path| self.fixed.get(&path).cloned().unwrap_or(path)).unwrap_or_default(),
                };
                let receiver = match &callee.node {
                    Node::Member(base, ..) => self.merge(base),
                    _ => "0".to_string(),
                };
                let index = self.sink.call(path, expr.line);
                let args: Vec<String> = args.iter().map(|arg| self.merge(arg)).collect();
                atoms.push(format!("[\"c\",{index},{receiver},[{}]]", args.join(",")));
            }
            // A subscript picks an element, so it is not the value read; the
            // functions in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            _ => atoms.extend(expr.path().map(|path| atom(&path))),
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
                Some(test) => self.statement(test),
                None if at > 0 => self.sink.event("[\"f\"]"),
                None => {}
            }
            if at == 0 {
                self.sink.event("[\"b\"]");
            }
            self.statement(arm);
        }
        self.sink.event("[\"j\"]");
    }
}
