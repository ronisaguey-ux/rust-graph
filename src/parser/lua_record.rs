//! What a Lua program records: one writer for both readers.
//!
//! A table that functions are put into is a type and they are its members:
//! `function M.a()`, `M.a = function() ... end`, `M = {a = function() ... end}`.
//! What its metatable looks a name up in is its base. The table a file returns
//! is what a `require` of it gives, so it is public, as are the functions that
//! are handed out in it.
//!
//! Only a function that is stored under a name is one of its own. One that is
//! an argument runs where it stands, on what is given with it.

use super::d_tree::{Expr, Node, Routine, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The name of the function or the table that a file returns without one.
const RETURNED: &str = "default";

/// How many bases are looked at to see that a table is not among its own.
const MAX_LINE: usize = 64;

/// The path of what is read or stored into. A `require` stands for its module.
fn path(expr: &Expr) -> Option<String> {
    match &expr.node {
        Node::Name(name) | Node::Declared(_, name) => Some(name.clone()),
        Node::Member(base, name, _) => Some(format!("{}.{name}", path(base)?)),
        Node::Import(modules) => modules.first().map(|module| module.path.clone()),
        _ => None,
    }
}

/// `f(args)`: the path of `f` and what it is given.
fn called(expr: &Expr) -> Option<(String, &[Expr])> {
    match &expr.node {
        Node::Call(callee, args) => Some((path(callee)?, args)),
        _ => None,
    }
}

/// The table that is written in a value: `{}`, `setmetatable({}, a)`, `a or {}`.
fn literal(value: &Expr) -> Option<&Type> {
    match &value.node {
        Node::Type(table) => Some(table),
        Node::Merge(items) => literal(items.last()?),
        Node::Call(_, args) if called(value).is_some_and(|(callee, _)| callee == "setmetatable") => literal(args.first()?),
        _ => None,
    }
}

/// The fields of a table that have a name.
fn fields(table: &Type) -> impl Iterator<Item = (&str, &Expr)> {
    table.body.iter().filter_map(|field| match &field.node {
        Node::Pair(key, value) => match &key.node {
            Node::Declared(_, name) => Some((name.as_str(), &**value)),
            _ => None,
        },
        _ => None,
    })
}

/// `require("a")` and `require("a").b`
fn required(value: &Expr) -> bool {
    match &value.node {
        Node::Import(_) => true,
        Node::Member(base, ..) => matches!(base.node, Node::Import(_)),
        _ => false,
    }
}

fn is_function(value: &Expr) -> bool {
    matches!(value.node, Node::Routine(_))
}

/// What a program says about its tables, wherever it does.
#[derive(Default)]
struct Tables {
    /// The tables that functions are put into.
    owners: HashSet<String>,
    /// The name of each table that is written out.
    names: HashMap<*const Type, String>,
    bases: BTreeMap<String, Vec<String>>,
    /// What the file returns.
    returned: Option<String>,
    /// The functions that others can use: the one that is returned, and those
    /// that are in the table that is, under their own names.
    shown: HashSet<String>,
    /// The functions that are in any table under their own names, and it.
    kept: Vec<(String, String)>,
}

impl Tables {
    fn of(program: &Expr) -> Tables {
        let mut tables = Tables::default();
        if let Node::Body(items) = &program.node {
            if let Some(Expr { node: Node::Return(Some(value)), .. }) = items.last() {
                tables.hand_out(value);
            }
        }
        // What an object is made of, for the table whose function makes it.
        let mut made = Vec::new();
        tables.learn(program, "", &mut made);
        for (owner, metatable) in made {
            if tables.owners.contains(&metatable) {
                tables.build(owner, metatable);
            }
        }
        let kept = std::mem::take(&mut tables.kept);
        let shown: Vec<String> = kept.into_iter().filter(|(table, _)| tables.is_shown(table)).map(|(_, name)| name).collect();
        tables.shown.extend(shown);
        tables
    }

    fn hand_out(&mut self, value: &Expr) {
        match (&value.node, called(value)) {
            (Node::Merge(items), _) => items.first().into_iter().for_each(|first| self.hand_out(first)),
            (_, Some((callee, [first, ..]))) if callee == "setmetatable" => self.hand_out(first),
            (Node::Type(table), _) => {
                self.returned = Some(RETURNED.to_string());
                self.write(RETURNED, table);
            }
            _ => {
                self.returned = path(value);
                self.shown.extend(self.returned.clone());
            }
        }
    }

    /// `a = a` in a table.
    fn keep(&mut self, table: &str, name: &str, value: &Expr) {
        if matches!(&value.node, Node::Name(function) if function == name) {
            self.kept.push((table.to_string(), name.to_string()));
        }
    }

    /// `name` finds in `base` what it does not have. No table is its own base.
    fn build(&mut self, name: String, base: String) {
        let mut line = vec![&base];
        let mut at = 0;
        while let Some(&behind) = line.get(at).filter(|_| at < MAX_LINE) {
            if *behind == name {
                return;
            }
            line.extend(self.bases.get(behind).into_iter().flatten());
            at += 1;
        }
        let bases = self.bases.entry(name).or_default();
        if !bases.contains(&base) {
            bases.push(base);
        }
    }

    /// `setmetatable(target, metatable)` in a function of `owner`.
    fn dress(&mut self, target: Option<&str>, metatable: &Expr, owner: &str, made: &mut Vec<(String, String)>) {
        let index = match &metatable.node {
            Node::Type(table) => fields(table).find(|(name, _)| *name == "__index").and_then(|(_, index)| path(index)),
            _ => path(metatable),
        };
        match (index, target) {
            (Some(index), Some(target)) if target != "self" && matches!(metatable.node, Node::Type(_)) => self.build(target.to_string(), index),
            (Some(index), _) if !owner.is_empty() => made.push((owner.to_string(), index)),
            _ => {}
        }
    }

    /// The table `name` is written out as `table`.
    fn write(&mut self, name: &str, table: &Type) {
        let name = self.names.entry(table).or_insert_with(|| name.to_string()).clone();
        for (field, value) in fields(table) {
            if is_function(value) {
                self.owners.insert(name.clone());
            }
            self.keep(&name, field, value);
            if let Some(inner) = literal(value) {
                self.write(&format!("{name}.{field}"), inner);
            }
        }
    }

    fn learn(&mut self, expr: &Expr, owner: &str, made: &mut Vec<(String, String)>) {
        match &expr.node {
            Node::Routine(routine) => {
                let around = routine.name.as_ref().and_then(|name| name.rsplit_once('.')).map(|(around, _)| around);
                let around = around.filter(|around| *around != "self");
                self.owners.extend(around.map(str::to_string));
                let owner = around.unwrap_or(owner);
                return expr.node.each(&mut |inner| self.learn(inner, owner, made));
            }
            Node::Assign(target, value, _) => {
                if let Some(target) = path(target) {
                    self.store(&target, value, owner, made);
                }
            }
            Node::Call(..) => {
                if let Some((callee, [target, metatable, ..])) = called(expr) {
                    if callee == "setmetatable" {
                        self.dress(path(target).as_deref(), metatable, owner, made);
                    }
                }
            }
            Node::Type(table) => {
                let named = self.names.contains_key(&(&**table as *const Type));
                if !named && fields(table).any(|(_, value)| is_function(value)) {
                    self.write(&format!("<anonymous>@{}", expr.line), table);
                }
            }
            _ => {}
        }
        expr.node.each(&mut |inner| self.learn(inner, owner, made));
    }

    fn store(&mut self, target: &str, value: &Expr, owner: &str, made: &mut Vec<(String, String)>) {
        let around = target.rsplit_once('.').filter(|(around, _)| *around != "self");
        if is_function(value) {
            self.owners.extend(around.map(|(around, _)| around.to_string()));
        }
        if let Some(table) = literal(value) {
            self.write(target, table);
            // `local mt = {__index = M}`
            if let Some(index) = fields(table).find(|(name, _)| *name == "__index").and_then(|(_, index)| path(index)) {
                self.build(target.to_string(), index);
            }
        }
        match around {
            Some((table, "__index")) => {
                if let Some(index) = path(value) {
                    self.build(table.to_string(), index);
                }
            }
            Some((table, name)) => self.keep(table, name, value),
            _ => {}
        }
        match called(value) {
            Some((callee, [_, metatable, ..])) if callee == "setmetatable" => self.dress(Some(target), metatable, owner, made),
            // `B = A:extend()`, `B = class("B", A)`
            Some((callee, args)) => {
                let base = if callee == "class" { args.get(1).and_then(path) } else { callee.strip_suffix(".extend").map(str::to_string) };
                if let Some(base) = base {
                    self.build(target.to_string(), base);
                }
            }
            None => {}
        }
    }

    /// Who requires this file can use the table `name`.
    fn is_shown(&self, name: &str) -> bool {
        let held = |table: &String| name.strip_prefix(table.as_str()).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'));
        self.returned.as_ref().is_some_and(held)
    }
}

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    tables: Tables,
    /// The tables that are written as types already.
    declared: HashSet<String>,
    /// The table that each name is an object of: none if it is not the same in
    /// all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The module each name stands for.
    modules: HashMap<String, String>,
    /// The table whose function is read.
    class: String,
    /// How many functions are around what is read.
    within: u32,
    /// What the `return`s of the closure being read have handed on. None in a
    /// function.
    handed: Option<Vec<String>>,
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer {
            sink,
            tables: Tables::of(program),
            declared: HashSet::new(),
            types: BTreeMap::new(),
            modules: HashMap::new(),
            class: String::new(),
            within: 0,
            handed: None,
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => self.hand_on(value.as_deref(), expr.line),
            Node::Assign(target, value, _) => self.assign(expr, target, value),
            Node::Routine(routine) if routine.name.is_some() => {
                self.define(routine.name.as_deref().unwrap_or_default(), routine, expr);
            }
            // `require "a"` for what it does, and for the globals it sets.
            Node::Import(modules) => modules.iter().for_each(|module| {
                let (module, alias) = (module.path.clone(), module.path.clone());
                self.sink.facts().imports.push(Import { line: expr.line, module, alias, kind: IMPORT_STAR, ..Import::default() });
            }),
            _ => self.plain(expr),
        }
    }

    fn plain(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    fn import(&mut self, line: u32, module: &str, name: &str, alias: &str) {
        let (module, name, alias) = (module.to_string(), name.to_string(), alias.to_string());
        self.sink.facts().imports.push(Import { line, module, name, alias, kind: IMPORT_MODULE });
    }

    /// `alias` is a module, or `name` in one. Who requires this file finds it
    /// under the table that is returned: `default` if that is no type.
    fn link(&mut self, line: u32, module: &str, name: &str, alias: &str) {
        self.import(line, module, name, alias);
        let shown = self.tables.returned.as_ref().filter(|table| !self.tables.owners.contains(*table));
        if let Some(rest) = shown.and_then(|table| alias.strip_prefix(table.as_str())).filter(|rest| rest.starts_with('.')) {
            let shared = format!("{RETURNED}{rest}");
            if shared != alias {
                self.import(line, module, name, &shared);
            }
        }
    }
}
