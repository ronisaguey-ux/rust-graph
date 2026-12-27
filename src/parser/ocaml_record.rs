//! What an OCaml file records: one writer for both readers.
//!
//! What a module binds is a function of it, a value without parameters too. In
//! a function only what takes parameters is one of its own; a plain `let` is an
//! assignment. `x |> f`, `f @@ x` and `x >>= f` hand on their value as `f x`
//! does.

use std::collections::HashSet;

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
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &[Expr]) {
        let mut writer = Writer { sink, modules: HashSet::new(), own: Vec::new() };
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
            Node::Open(path, whole) => self.import(path, if *whole { "" } else { path }, IMPORT_STAR, item.line),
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
                self.sink.event(&format!("[\"r\",{},{merged}]", value.line));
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
        let names: Vec<String> = param.names.iter().filter(|other| **other != name).cloned().collect();
        let value = if name == "_" { "0".to_string() } else { atom(&name) };
        self.bind(&names, &value, param.line);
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
        let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
        self.sink.event(&format!("[\"a\",{line},[{}],{value},{weak}]", names.join(",")));
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32) {
        if !names.is_empty() {
            self.assign(names, value, line, 0);
        }
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn merge(&mut self, expr: &Expr) -> String {
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged(atoms)
    }
