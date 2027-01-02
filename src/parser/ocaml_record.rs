//! What an OCaml file records: one writer for both readers.
//!
//! What a module binds is a function of it, a value without parameters too. In
//! a function only what takes parameters is one of its own; a plain `let` is an
//! assignment. `x |> f`, `f @@ x` and `x >>= f` hand on their value as `f x`
//! does.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::fortran::merged;
use super::ocaml_tree::{Arg, Arm, Binding, Class, Expr, Module, Node, Pattern};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};

/// Where a line stands.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    Module,
    /// In a `module type` or a `class type`: what it names is part of it.
    Interface,
    Class,
    Local,
}

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The modules that the file declares.
    modules: HashSet<String>,
    /// The names that the objects around what is read have for themselves.
    own: Vec<Option<String>>,
    /// Reusable buffer for formatting single flow events without per-event heap allocations.
    buf: String,
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &[Expr]) {
        let mut writer = Writer { sink, modules: HashSet::new(), own: Vec::new(), buf: String::with_capacity(64) };
        writer.lines(program, Place::Module);
    }

    fn lines(&mut self, items: &[Expr], place: Place) {
        items.iter().for_each(|item| self.line(item, place));
    }

    fn line(&mut self, item: &Expr, place: Place) {
        match &item.node {
            Node::Let(bindings) => {
                for binding in bindings {
                    match place == Place::Module || binding.takes() {
                        true => self.function(binding, place),
                        false => self.store(binding),
                    }
                }
            }
            Node::Module(module) => self.module(module, item, place),
            Node::Open(path, whole) => {
                if *whole && place == Place::Module && self.sink.owner().is_empty() && self.modules.contains(path.split('.').next().unwrap_or(path)) {
                    let bases = &mut self.sink.facts().symbols[0].bases;
                    if !bases.iter().any(|b| b == path) {
                        bases.push(path.clone());
                    }
                }
                self.import(path, if *whole { "" } else { path }, IMPORT_STAR, item.line);
            }
            Node::Structure(items) => self.lines(items, place),
            Node::Class(class) => self.class(class, item, place),
            Node::External(name) => {
                self.open(name, Vec::new(), item.line, place);
                self.sink.close(item.end);
            }
            // What only a signature names is declared in another file.
            Node::Declared(name) if place == Place::Interface => {
                self.open(name, Vec::new(), item.line, place);
                self.sink.close(item.end);
            }
            Node::Declared(_) => {}
            Node::Action(binding) => self.function(binding, place),
            Node::Attribute(binding) => self.store(binding),
            Node::Inherit(base) => {
                let mut atoms = Vec::new();
                match &base.node {
                    Node::Apply(head, args) if matches!(head.node, Node::Name(_)) => args.iter().for_each(|arg| self.value(&arg.value, &mut atoms)),
                    Node::Name(_) => {}
                    _ => self.value(base, &mut atoms),
                }
                self.effect(&merged(atoms), item.line);
            }
            _ => {
                let value = self.merge(item);
                self.effect(&value, item.line);
            }
        }
    }

    fn import(&mut self, path: &str, alias: &str, kind: u8, line: u32) {
        if self.modules.contains(path.split('.').next().unwrap_or(path)) {
            return;
        }
        let import = Import { line, module: path.to_string(), name: String::new(), alias: alias.to_string(), kind };
        self.sink.facts().imports.push(import);
    }

    fn open(&mut self, name: &str, params: Vec<String>, line: u32, place: Place) {
        let owner = if place == Place::Local { String::new() } else { self.sink.owner() };
        self.sink.open_in(name.to_string(), owner, params, line);
        if place != Place::Local {
            self.expose();
        }
    }

    /// Other files can use what was just opened.
    fn expose(&mut self) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn module(&mut self, module: &Module, item: &Expr, place: Place) {
        let shape = &module.shape;
        let known = |path: &str| self.modules.contains(path.split('.').next().unwrap_or(path));
        if shape.items.is_empty() && shape.given.is_empty() && !module.kind {
            // `module M = N` gives a module of another file a second name.
            match &shape.path {
                Some(path) if !shape.applied && !known(path) => {
                    return self.import(path, &module.name, IMPORT_MODULE, item.line);
                }
                Some(_) => {}
                None => return,
            }
        }
        // What a module includes is part of it, as is what a functor makes.
        let mut bases: Vec<String> = shape.path.iter().cloned().collect();
        shape.items.iter().for_each(|item| included(item, &mut bases));
        self.sink.contain(module.name.clone(), bases, item.line);
        self.expose();
        self.lines(&shape.given, Place::Local);
        self.lines(&shape.items, if module.kind { Place::Interface } else { Place::Module });
        self.sink.close(item.end);
        if !module.kind && place != Place::Interface {
            self.modules.insert(module.name.clone());
        }
    }

    fn class(&mut self, class: &Class, item: &Expr, place: Place) {
        let mut bases = Vec::new();
        ancestors(&class.body, &mut bases);
        self.sink.contain(class.name.clone(), bases, item.line);
        self.expose();
        self.params(&class.params);
        match place {
            Place::Interface => {
                if let Node::Object(_, items) = &class.body.node {
                    self.lines(items, Place::Interface);
                }
            }
            _ => self.made(&class.body),
        }
        self.sink.close(item.end);
    }

    /// The body of a class: what stands around its `object` comes first.
    fn made(&mut self, body: &Expr) {
        match &body.node {
            Node::Object(own, items) => {
                self.own.push(own.clone());
                self.lines(items, Place::Class);
                self.own.pop();
            }
            Node::Fun(params, body) => {
                self.params(params);
                self.made(body);
            }
            Node::Block(items) => {
                for item in items {
                    match item.node {
                        Node::Object(..) | Node::Fun(..) => self.made(item),
                        _ => self.line(item, Place::Local),
                    }
                }
            }
            Node::Apply(_, args) => {
                for arg in args {
                    let value = self.merge(&arg.value);
                    self.effect(&value, arg.value.line);
                }
            }
            _ => {}
        }
    }

    fn function(&mut self, binding: &Binding, place: Place) {
        let Some(name) = &binding.name else { return self.store(binding) };
        let mut params: Vec<&Pattern> = binding.params.iter().collect();
        let mut value = binding.value.as_ref();
        while let Some(Expr { node: Node::Fun(more, body), .. }) = value {
            params.extend(more);
            value = Some(body);
        }
        let mut names: Vec<String> = params.iter().filter(|param| !param.unit).map(|param| param.named()).collect();
        if let Some(Expr { node: Node::Function(_), .. }) = value {
            names.push("_".to_string());
        }
        self.open(name, names, binding.line, place);
        params.iter().for_each(|param| self.param(param));
        if let Some(value) = value {
            let mut atoms = Vec::new();
            self.value(value, &mut atoms);
            let merged = merged(atoms);
            if merged != "0" {
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{},{merged}]", value.line);
                self.sink.event(&self.buf);
            }
        }
        self.sink.close(binding.end);
    }

    fn params(&mut self, params: &[Pattern]) {
        params.iter().for_each(|param| self.param(param));
    }

    /// The variables that a parameter binds besides its own name.
    fn param(&mut self, param: &Pattern) {
        let name = param.named();
        if let Some(default) = &param.default {
            let value = self.merge(default);
            self.assign(&[name.clone()], &value, param.line, 1);
        }
        if param.names.iter().any(|other| *other != name) {
            let names: Vec<String> = param.names.iter().filter(|other| **other != name).cloned().collect();
            let value = if name == "_" { "0".to_string() } else { atom(&name) };
            self.bind(&names, &value, param.line);
        }
    }

    /// `x = value`, `a, b = value` for the lines that follow.
    fn store(&mut self, binding: &Binding) {
        let value = binding.value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
        let line = binding.line;
        match &binding.name {
            Some(name) => self.assign(std::slice::from_ref(name), &value, line, 0),
            None if binding.pattern.names.is_empty() => self.effect(&value, line),
            None => self.assign(&binding.pattern.names, &value, line, 0),
        }
    }

    fn assign(&mut self, names: &[String], value: &str, line: u32, weak: u8) {
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.buf.push(',');
            }
            self.buf.push_str(&quoted(name));
        }
        let _ = write!(self.buf, "],{value},{weak}]");
        self.sink.event(&self.buf);
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32) {
        if !names.is_empty() {
            self.assign(names, value, line, 0);
        }
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.buf.clear();
            let _ = write!(self.buf, "[\"x\",{line},{value}]");
            self.sink.event(&self.buf);
        }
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
            Node::Constant | Node::Unit => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Field(base, _) => self.value(base, atoms),
            Node::Index(base, index) => {
                self.value(base, atoms);
                self.value(index, atoms);
            }
            Node::Method(..) | Node::New(_) => self.call(expr, &[], atoms),
            Node::Apply(head, args) => self.call(head, args, atoms),
            Node::Group(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Assign(target, value) => self.changed(target, value, expr.line),
            Node::Block(items) => {
                let Some((last, before)) = items.split_last() else { return };
                self.lines(before, Place::Local);
                match last.node {
                    Node::Let(_) | Node::Module(_) | Node::Open(..) => self.line(last, Place::Local),
                    _ => self.value(last, atoms),
                }
            }
            Node::Fun(..) | Node::Function(_) => self.applied(expr, Vec::new(), atoms),
            Node::If(test, then, other) => {
                let value = self.merge(test);
                self.effect(&value, test.line);
                self.sink.event("[\"b\"]");
                self.value(then, atoms);
                if let Some(other) = other {
                    self.sink.event("[\"e\"]");
                    self.sink.event("[\"f\"]");
                    self.value(other, atoms);
                }
                self.sink.event("[\"j\"]");
            }
            Node::Match(value, arms) => {
                let line = value.line;
                let value = self.merge(value);
                self.choose(&value, arms, line, atoms);
            }
            Node::Try(body, arms) => {
                self.sink.event("[\"b\"]");
                self.value(body, atoms);
                for arm in arms {
                    self.sink.event("[\"e\"]");
                    self.arm(arm, "0", atoms);
                }
                self.sink.event("[\"j\"]");
            }
            Node::While(test, body) => {
                let value = self.merge(test);
                self.effect(&value, test.line);
                self.sink.event("[\"b\"]");
                self.line(body, Place::Local);
                self.sink.event("[\"j\"]");
            }
            Node::For(name, over, body) => {
                self.sink.event("[\"b\"]");
                let value = self.merge(over);
                self.bind(&name.names, &value, expr.line);
                self.line(body, Place::Local);
                self.sink.event("[\"j\"]");
            }
            Node::Object(..) => {
                self.sink.contain_in(format!("<anonymous>@{}", expr.line), String::new(), Vec::new(), expr.line);
                self.made(expr);
                self.sink.close(expr.end);
            }
            _ => self.line(expr, Place::Local),
        }
    }

    /// `a.x <- value`
    fn changed(&mut self, target: &Expr, value: &Expr, line: u32) {
        if !matches!(target.node, Node::Name(_)) {
            // `(f x).size <- 1`, `a.(f x) <- 1`
            let mut atoms = Vec::new();
            match &target.node {
                Node::Index(_, index) => self.value(index, &mut atoms),
                _ => self.value(target, &mut atoms),
            }
            self.effect(&merged(atoms), line);
        }
        let value = self.merge(value);
        match target.path() {
            Some(path) => self.assign(&[path.to_string()], &value, line, u8::from(!matches!(target.node, Node::Name(_)))),
            None => self.effect(&value, line),
        }
    }

    fn choose(&mut self, value: &str, arms: &[Arm], line: u32, atoms: &mut Vec<String>) {
        if !arms.iter().any(|arm| !arm.pattern.names.is_empty()) {
            self.effect(value, line);
        }
        for (at, arm) in arms.iter().enumerate() {
            self.sink.event(if at == 0 { "[\"b\"]" } else { "[\"e\"]" });
            self.arm(arm, value, atoms);
        }
        if !arms.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn arm(&mut self, arm: &Arm, value: &str, atoms: &mut Vec<String>) {
        self.bind(&arm.pattern.names, value, arm.pattern.line);
        if let Some(test) = &arm.test {
            let value = self.merge(test);
            self.effect(&value, test.line);
        }
        self.value(&arm.value, atoms);
    }

    /// `f x y`
    fn call(&mut self, head: &Expr, args: &[Arg], atoms: &mut Vec<String>) {
        let (path, receiver) = match &head.node {
            Node::Name(name) | Node::New(name) => match name.rsplit_once('.') {
                Some((before, _)) => (name.clone(), atom(before)),
                None => (name.clone(), "0".to_string()),
            },
            Node::Method(base, method) => match base.path() {
                Some(of) if self.own.iter().any(|own| own.as_deref() == Some(of)) => (format!("self.{method}"), atom("self")),
                Some(of) => (format!("{of}.{method}"), atom(of)),
                None => (format!(".{method}"), self.merge(base)),
            },
            Node::Field(base, field) => (format!(".{field}"), self.merge(base)),
            Node::Fun(..) | Node::Function(_) => {
                let values = args.iter().filter(|arg| !matches!(arg.value.node, Node::Unit)).map(|arg| self.merge(&arg.value)).collect();
                return self.applied(head, values, atoms);
            }
            _ => {
                self.value(head, atoms);
                return args.iter().for_each(|arg| self.value(&arg.value, atoms));
            }
        };
        // A call comes before those in what it is given.
        let index = self.sink.call(path, head.line);
        let mut buf = String::with_capacity(24 + receiver.len());
        let _ = write!(buf, "[\"c\",{index},{receiver},[");
        let mut first = true;
        for arg in args.iter().filter(|arg| !matches!(arg.value.node, Node::Unit)) {
            if !first {
                buf.push(',');
            }
            first = false;
            let value = self.merge(&arg.value);
            match &arg.name {
                Some(name) => {
                    let _ = write!(buf, "[\"k\",{},{value}]", quoted(name));
                }
                None => buf.push_str(&value),
            }
        }
        buf.push_str("]]");
        atoms.push(buf);
    }

    /// A function without a name that is given `values`: its body stands here.
    fn applied(&mut self, function: &Expr, values: Vec<String>, atoms: &mut Vec<String>) {
        let mut values = values.into_iter();
        match &function.node {
            Node::Fun(params, body) => {
                for param in params.iter().filter(|param| !param.unit) {
                    let value = values.next().unwrap_or_else(|| "0".to_string());
                    if let Some(default) = &param.default {
                        let value = self.merge(default);
                        self.effect(&value, param.line);
                    }
                    self.bind(&param.names, &value, param.line);
                }
                self.value(body, atoms);
            }
            Node::Function(arms) => {
                let value = values.next().unwrap_or_else(|| "0".to_string());
                self.choose(&value, arms, function.line, atoms);
            }
            _ => {}
        }
        atoms.extend(values.filter(|value| value != "0"));
    }
}

impl Binding {
    /// `f x = ...`, `f = fun x -> ...`
    fn takes(&self) -> bool {
        let function = self.value.as_ref().is_some_and(|value| matches!(value.node, Node::Fun(..) | Node::Function(_)));
        self.name.is_some() && (!self.params.is_empty() || function)
    }
}

impl Pattern {
    /// The name that a parameter goes by: its label, or the variable it is.
    fn named(&self) -> String {
        let own = self.names.first().filter(|_| self.whole);
        self.label.as_ref().or(own).cloned().unwrap_or_else(|| "_".to_string())
    }
}

/// What a line of a module or a class type adds to it from elsewhere.
fn included(item: &Expr, out: &mut Vec<String>) {
    match &item.node {
        Node::Open(path, true) => out.push(path.clone()),
        Node::Structure(items) => items.iter().for_each(|item| included(item, out)),
        Node::Inherit(base) => ancestors(base, out),
        _ => {}
    }
}

/// The classes that a class builds on.
fn ancestors(body: &Expr, out: &mut Vec<String>) {
    match &body.node {
        Node::Name(name) => out.push(name.clone()),
        Node::Apply(head, _) => ancestors(head, out),
        Node::Fun(_, body) => ancestors(body, out),
        Node::Block(items) => items.last().into_iter().for_each(|item| ancestors(item, out)),
        Node::Object(_, items) => {
            for item in items {
                if let Node::Inherit(base) = &item.node {
                    ancestors(base, out);
                }
            }
        }
        _ => {}
    }
}
