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
use std::fmt::Write as _;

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
    /// Reusable buffer for formatting JSON events.
    buf: String,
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
        Writer { sink, fixed, groups, links, program: String::new(), buf: String::with_capacity(128) }.statement(&body);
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
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{},{value}]", expr.line);
                self.sink.event(&self.buf);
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
            self.buf.clear();
            let _ = write!(self.buf, "[\"x\",{line},{value}]");
            self.sink.event(&self.buf);
        }
    }

    fn assign(&mut self, target: &Expr, value: &Expr, adds: bool, line: u32) {
        let value = self.merge(value);
        let (mut names, mut weak, mut calls) = (Vec::<String>::new(), adds, Vec::new());
        let mut seen: Option<HashSet<String>> = None;
        let line_links = self.links.get(&line);
        each_target(target, &mut |path, part| {
            weak |= part;
            let is_link = line_links.is_some_and(|names| names.iter().any(|name| name == &path));
            let key = path.rsplit('.').next().unwrap_or(&path);
            let fields = if is_link { None } else { self.groups.get(&path).or_else(|| self.groups.get(key)) };
            if seen.is_none() && (names.len() + fields.map_or(0, Vec::len) >= 8) {
                let mut set = HashSet::with_capacity(names.len() + fields.map_or(0, Vec::len) + 1);
                for existing in &names {
                    set.insert(existing.clone());
                }
                seen = Some(set);
            }
            let push_unique = |item: String, names: &mut Vec<String>, seen: &mut Option<HashSet<String>>| {
                if let Some(set) = seen.as_mut() {
                    if set.insert(item.clone()) {
                        names.push(item);
                    }
                } else if !names.contains(&item) {
                    names.push(item);
                }
            };
            push_unique(path, &mut names, &mut seen);
            // A move into a group changes every named field under it.
            if let Some(fields) = fields {
                for field in fields {
                    push_unique(field.clone(), &mut names, &mut seen);
                }
            }
        });
        self.calls_in(target, &mut calls);
        self.effect(&merged(calls), line);
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.buf.push(',');
            }
            self.buf.push_str(&quoted(name));
        }
        let _ = write!(self.buf, "],{value},{}]", u8::from(weak));
        self.sink.event(&self.buf);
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
                let mut call_buf = String::with_capacity(24 + args.len() * 12);
                let _ = write!(call_buf, "[\"c\",{index},{receiver},[");
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        call_buf.push(',');
                    }
                    call_buf.push_str(&self.merge(arg));
                }
                call_buf.push_str("]]");
                atoms.push(call_buf);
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
