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
use std::fmt::Write as _;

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

/// The metatable a value stands for: `mt` or `{ __index = M }`.
fn metatable_of(value: &Expr) -> Option<String> {
    match &value.node {
        Node::Type(table) => fields(table).find(|(name, _)| *name == "__index").and_then(|(_, index)| path(index)),
        _ => path(value),
    }
}

/// The metatable that `setmetatable(target, mt)` gives.
fn metatable_given(value: &Expr) -> Option<String> {
    match called(value) {
        Some((callee, [_, metatable, ..])) if callee == "setmetatable" => metatable_of(metatable),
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
    /// The functions defined in this file, by their full key (`f`, `M.f`).
    functions: HashSet<String>,
    /// Table fields that store a named value: `(table, key, target)`.
    kept: Vec<(String, String, String)>,
    /// Renamed exports on the returned table: `exported_path -> target_key`.
    exports: BTreeMap<String, Option<String>>,
    /// Renamed aliases on any named table: `table.key -> target_key`.
    aliases: BTreeMap<String, Option<String>>,
    /// The metatables that each function returns.
    returns: HashMap<String, Vec<String>>,
    /// The table that each function returning an object makes.
    makers: BTreeMap<String, String>,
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
        tables.learn_makers();
        let kept = std::mem::take(&mut tables.kept);
        for (table, key, target) in kept {
            let shown = tables.is_shown(&table);
            if key == target {
                if shown {
                    tables.shown.insert(target);
                }
            } else if tables.functions.contains(&target) {
                if shown {
                    tables.shown.insert(target.clone());
                    if let Some(export_path) = tables.export_path(&table, &key) {
                        record_unique(&mut tables.exports, export_path, &target);
                    }
                }
                if table != RETURNED {
                    record_unique(&mut tables.aliases, format!("{table}.{key}"), &target);
                }
            }
        }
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

    /// `a = b` in a table: same-name or renamed function export/alias.
    fn keep(&mut self, table: &str, name: &str, value: &Expr) {
        if let Some(target) = path(value) {
            self.kept.push((table.to_string(), name.to_string(), target));
        }
    }

    /// Relative path under the returned table for `table.key`, if `table` is shown.
    fn export_path(&self, table: &str, key: &str) -> Option<String> {
        let returned = self.returned.as_deref()?;
        let rest = table.strip_prefix(returned)?;
        if rest.is_empty() {
            Some(key.to_string())
        } else {
            rest.strip_prefix('.').map(|sub| format!("{sub}.{key}"))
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

    /// The table a metatable stands for: itself, or its `__index` in it.
    fn class_of_metatable(&self, metatable: &str) -> Option<String> {
        let mut line: Vec<&str> = vec![metatable];
        let mut at = 0;
        while let Some(&behind) = line.get(at).filter(|_| at < MAX_LINE) {
            if self.owners.contains(behind) {
                return Some(behind.to_string());
            }
            line.extend(self.bases.get(behind).into_iter().flatten().map(String::as_str));
            at += 1;
        }
        None
    }

    /// Pairs the functions that return an object with its table.
    fn learn_makers(&mut self) {
        let returns = std::mem::take(&mut self.returns);
        for (name, metatables) in returns {
            let mut class: Option<String> = None;
            let mut many = false;
            for metatable in metatables {
                let Some(found) = self.class_of_metatable(&metatable) else { continue };
                match &class {
                    Some(known) if known != &found => {
                        many = true;
                        break;
                    }
                    Some(_) => {}
                    None => class = Some(found),
                }
            }
            if let (Some(class), false) = (class, many) {
                self.makers.insert(name, class);
            }
        }
    }

    /// The metatables that a function returns.
    fn record_routine(&mut self, name: &str, routine: &Routine) {
        let mut aliases: HashMap<String, Option<String>> = HashMap::new();
        let mut found = Vec::new();
        for item in &routine.body {
            Self::scan_returns(item, &mut aliases, &mut found);
        }
        if !found.is_empty() {
            self.returns.entry(name.to_string()).or_default().extend(found);
        }
    }

    /// The returns of a function body, with the locals that hold its object.
    fn scan_returns(expr: &Expr, aliases: &mut HashMap<String, Option<String>>, found: &mut Vec<String>) {
        match &expr.node {
            Node::Return(value) => {
                if let Some(value) = value.as_deref() {
                    let first = match &value.node {
                        Node::Merge(items) => items.first().unwrap_or(value),
                        _ => value,
                    };
                    if let Some(metatable) = metatable_given(first) {
                        found.push(metatable);
                    } else if let Node::Name(name) = &first.node {
                        if let Some(Some(metatable)) = aliases.get(name) {
                            found.push(metatable.clone());
                        }
                    }
                }
            }
            Node::Routine(_) => {}
            Node::Assign(target, value, _) => {
                if let Some(name) = path(target) {
                    if let Some(metatable) = metatable_given(value) {
                        let slot = aliases.entry(name).or_insert_with(|| Some(metatable.clone()));
                        if slot.as_deref() != Some(metatable.as_str()) {
                            *slot = None;
                        }
                    } else if let Some(slot) = aliases.get_mut(&name) {
                        if slot.is_some() {
                            *slot = None;
                        }
                    }
                }
                Self::scan_returns(target, aliases, found);
                Self::scan_returns(value, aliases, found);
            }
            Node::Body(items) | Node::Merge(items) | Node::Case(items) => {
                items.iter().for_each(|inner| Self::scan_returns(inner, aliases, found));
            }
            Node::Branch(arms) => {
                for (test, arm) in arms {
                    if let Some(test) = test {
                        Self::scan_returns(test, aliases, found);
                    }
                    Self::scan_returns(arm, aliases, found);
                }
            }
            Node::While(_, body) => Self::scan_returns(body, aliases, found),
            _ => {}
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
                self.functions.insert(format!("{name}.{field}"));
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
                if let Some(name) = &routine.name {
                    self.functions.insert(name.clone());
                    self.record_routine(name, routine);
                }
                let around = routine.name.as_ref().and_then(|name| name.rsplit_once('.')).map(|(around, _)| around);
                let around = around.filter(|around| *around != "self");
                self.owners.extend(around.map(str::to_string));
                let owner = around.unwrap_or(owner);
                return expr.node.each(&mut |inner| self.learn(inner, owner, made));
            }
            Node::Assign(target, value, _) => {
                if let (Some(name), Node::Routine(routine)) = (path(target), &value.node) {
                    self.functions.insert(name.clone());
                    if routine.name.is_none() {
                        self.record_routine(&name, routine);
                    }
                }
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
    /// Local names bound to a member of a required module (`local f = mod.f`).
    imported_fns: HashSet<String>,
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
            imported_fns: HashSet::new(),
            class: String::new(),
            within: 0,
            handed: None,
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        let vars = &mut writer.sink.facts().vars;
        vars.extend(known);
        for (export, target) in writer.tables.exports {
            if let Some(target) = target {
                vars.push((format!("export {export}"), target));
            }
        }
        for (alias, target) in writer.tables.aliases {
            if let Some(target) = target {
                vars.push((format!("alias {alias}"), target));
            }
        }
        for (maker, class) in writer.tables.makers {
            vars.push((format!("returns {maker}"), class));
        }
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

    /// `return value`
    fn hand_on(&mut self, value: Option<&Expr>, line: u32) {
        if let Some(Expr { node: Node::Routine(routine), line, end, .. }) = value.filter(|_| self.within == 0) {
            let shown = Expr { shown: true, ..Expr::nothing(*line, *end) };
            return self.define(RETURNED, routine, &shown);
        }
        // What the file returns is what another one gave to it.
        let given = value.filter(|_| self.within == 0).and_then(|value| self.module(value));
        if let Some((module, picked)) = &given {
            self.import(line, module, picked, RETURNED);
        }
        let value = match value {
            Some(value) if given.is_some() && required(value) => path(value).map_or_else(|| "0".to_string(), |path| atom(&path)),
            Some(value) => self.merge(value),
            None => "0".to_string(),
        };
        match &mut self.handed {
            Some(handed) if value != "0" => handed.push(value),
            Some(_) => {}
            None => self.sink.event(&format!("[\"r\",{line},{value}]")),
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
        let mut event = String::with_capacity(24 + value.len() + names.len() * 12);
        let _ = write!(event, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                event.push(',');
            }
            event.push_str(&quoted(name));
        }
        let _ = write!(event, "],{value},{}]", u8::from(weak));
        self.sink.event(&event);
    }

    fn merge(&mut self, expr: &Expr) -> String {
        match &expr.node {
            Node::Constant | Node::Text(_) => return "0".to_string(),
            Node::Name(name) | Node::Declared(_, name) => return atom(name),
            _ => {}
        }
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged(atoms)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Name(name) | Node::Declared(_, name) => atoms.push(atom(name)),
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Import(modules) => {
                for module in modules {
                    self.import(expr.line, &module.path, "", &module.path);
                    atoms.push(atom(&module.path));
                }
            }
            Node::Member(base, ..) => match path(expr) {
                Some(path) => {
                    self.required(base);
                    atoms.push(atom(&path));
                }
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
                if !matches!(key.node, Node::Declared(..)) {
                    self.calls_in(key, atoms);
                }
                self.value(value, atoms);
            }
            Node::Type(table) => self.table(table, expr, atoms),
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, "0", expr.line, atoms),
            Node::Constant | Node::Text(_) => {}
            _ => self.statement(expr),
        }
    }

    /// `require("a").b`: the module is imported where it is read.
    fn required(&mut self, base: &Expr) {
        match &base.node {
            Node::Member(base, ..) => self.required(base),
            Node::Import(_) => drop(self.merge(base)),
            _ => {}
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let start = atoms.len();
        self.value(expr, atoms);
        let mut write = start;
        for read in start..atoms.len() {
            if atoms[read].starts_with("[\"c\"") {
                if write != read {
                    atoms.swap(write, read);
                }
                write += 1;
            }
        }
        atoms.truncate(write);
    }

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)]) {
        for (at, (test, arm)) in arms.iter().enumerate() {
            if at > 0 {
                self.sink.event("[\"e\"]");
            }
            match test {
                Some(test) => self.plain(test),
                None => self.sink.event("[\"f\"]"),
            }
            if at == 0 {
                self.sink.event("[\"b\"]");
            }
            self.statement(arm);
        }
        self.sink.event("[\"j\"]");
    }

    /// `{a = b, c}`: the functions in it are its members.
    fn table(&mut self, table: &Type, expr: &Expr, atoms: &mut Vec<String>) {
        let name = self.tables.names.get(&(table as *const Type)).cloned();
        if let Some(name) = &name {
            self.declare(name, expr.line, expr.end);
        }
        for field in &table.body {
            let function = match (&field.node, &name) {
                (Node::Pair(key, value), Some(name)) => match (&key.node, &value.node) {
                    (Node::Declared(_, key), Node::Routine(routine)) => Some((format!("{name}.{key}"), routine, value.end)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((name, routine, end)) = function {
                self.define(&name, routine, &Expr::nothing(field.line, end));
            } else if !name.as_ref().is_some_and(|name| self.holds(name, field)) {
                self.value(field, atoms);
            }
        }
    }

    /// Imports the module in the field of the table `name`. True if there is no
    /// more to read in it.
    fn holds(&mut self, name: &str, field: &Expr) -> bool {
        let Node::Pair(key, value) = &field.node else { return false };
        let (Node::Declared(_, key), Some((module, picked))) = (&key.node, self.module(value)) else { return false };
        self.link(field.line, &module, &picked, &format!("{name}.{key}"));
        required(value)
    }

    /// Writes the table `name` as a type, if functions are put into it.
    fn declare(&mut self, name: &str, line: u32, end: u32) {
        if self.tables.owners.contains(name) && self.declared.insert(name.to_string()) {
            let bases = self.tables.bases.get(name).cloned().unwrap_or_default();
            self.sink.contain_in(name.to_string(), String::new(), bases, line);
            if self.tables.is_shown(name) {
                self.expose();
            }
            self.sink.close(end);
        }
    }

    /// Other files can use what was just opened.
    fn expose(&mut self) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    /// Writes a function under its name: `a`, `a.b`, `self.a`.
    fn define(&mut self, path: &str, routine: &Routine, expr: &Expr) {
        let (owner, name) = match path.rsplit_once('.') {
            Some(("self", name)) => (self.class.clone(), name),
            Some((owner, name)) => (owner.to_string(), name),
            None => (String::new(), path),
        };
        self.declare(&owner, expr.line, expr.line);
        let class = if owner.is_empty() { self.class.clone() } else { owner.clone() };
        let shown = expr.shown || if owner.is_empty() { self.tables.shown.contains(name) } else { self.tables.is_shown(&owner) || self.tables.shown.contains(path) };
        let class = std::mem::replace(&mut self.class, class);
        let handed = self.handed.take();
        self.within += 1;
        self.sink.open_in(name.to_string(), owner, params_of(routine), expr.line);
        if shown {
            self.expose();
        }
        routine.body.iter().for_each(|item| self.statement(item));
        self.sink.close(expr.end);
        self.within -= 1;
        (self.class, self.handed) = (class, handed);
    }

    /// A function without a name, where it is written. `from` is what it is
    /// given.
    fn closure(&mut self, routine: &Routine, from: &str, line: u32, atoms: &mut Vec<String>) {
        self.sink.event("[\"b\"]");
        let params = params_of(routine);
        if !params.is_empty() {
            self.bind(&params, from, line, false);
        }
        self.within += 1;
        let handed = self.handed.replace(Vec::new());
        routine.body.iter().for_each(|item| self.statement(item));
        atoms.extend(std::mem::replace(&mut self.handed, handed).unwrap_or_default());
        self.within -= 1;
        self.sink.event("[\"j\"]");
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => {
                let receiver = self.merge(base);
                (path(callee).unwrap_or_else(|| format!(".{name}")), receiver, *line)
            }
            // `require("a")(b)`
            Node::Import(modules) => {
                let receiver = self.merge(callee);
                (modules.first().map(|module| module.path.clone()).unwrap_or_default(), receiver, callee.line)
            }
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        // A function is given what is passed along with it.
        let from = if args.iter().any(|arg| matches!(arg.node, Node::Routine(_))) {
            let parts: Vec<String> = args.iter().filter_map(self::path).map(|path| atom(&path)).collect();
            merged(parts)
        } else {
            String::new()
        };
        let mut call_atom = String::with_capacity(24 + receiver.len() + args.len() * 12);
        let _ = write!(call_atom, "[\"c\",{index},{receiver},[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                call_atom.push(',');
            }
            match &arg.node {
                Node::Routine(routine) => {
                    let mut inner = Vec::new();
                    self.closure(routine, &from, arg.line, &mut inner);
                    call_atom.push_str(&merged(inner));
                }
                _ => call_atom.push_str(&self.merge(arg)),
            }
        }
        call_atom.push_str("]]");
        atoms.push(call_atom);
    }

    /// The module that a value is, and the one thing it picks from it.
    fn module(&self, value: &Expr) -> Option<(String, String)> {
        match &value.node {
            Node::Import(modules) => Some((modules.first()?.path.clone(), String::new())),
            Node::Name(name) => Some((self.modules.get(name)?.clone(), String::new())),
            Node::Merge(items) => items.iter().find(|item| matches!(item.node, Node::Import(_))).and_then(|item| self.module(item)),
            Node::Member(base, name, _) => {
                let module = match &base.node {
                    Node::Import(modules) => modules.first()?.path.clone(),
                    _ => self.modules.get(&path(base)?)?.clone(),
                };
                Some((module, name.clone()))
            }
            _ => None,
        }
    }

    /// The table that a value is an object of.
    fn made(&self, value: &Expr) -> Option<String> {
        let (callee, args) = called(value)?;
        if callee == "setmetatable" {
            let metatable = metatable_of(args.get(1)?)?;
            return self.tables.class_of_metatable(&metatable);
        }
        if let Some(class) = self.tables.makers.get(&callee) {
            return Some(class.clone());
        }
        let class = [".new", ".init", ".create"].iter().find_map(|maker| callee.strip_suffix(maker)).unwrap_or(&callee);
        let required = matches!(&value.node, Node::Call(callee, _) if matches!(&callee.node, Node::Member(base, ..) if matches!(base.node, Node::Import(_))));
        if required || self.tables.owners.contains(class) || self.modules.contains_key(class) {
            return Some(class.to_string());
        }
        let head = callee.split('.').next().unwrap_or("");
        if self.modules.contains_key(head) || self.imported_fns.contains(&callee) {
            return Some(format!("call {callee}"));
        }
        None
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class.filter(|class| class != name) else { return };
        let known = self.types.entry(name.to_string()).or_insert_with(|| Some(class.clone()));
        if known.as_ref() != Some(&class) {
            *known = None;
        }
    }

    /// `target = value`
    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr) {
        if let Some(name) = path(target) {
            if let Node::Routine(routine) = &value.node {
                return self.define(&name, routine, expr);
            }
            let plain = matches!(value.node, Node::Name(_)) && !name.contains('.');
            if let Some((module, picked)) = self.module(value).filter(|_| !plain) {
                self.link(expr.line, &module, &picked, &name);
                if picked.is_empty() {
                    self.modules.insert(name.clone(), module);
                } else {
                    self.imported_fns.insert(name.clone());
                }
                if required(value) {
                    return;
                }
            }
            if literal(value).is_none() {
                self.declare(&name, expr.line, expr.end);
            }
            self.typed(&name, self.made(value));
        }
        // `local a, err = b.new()`
        if let Node::Merge(targets) = &target.node {
            if let Some(name) = targets.first().and_then(path) {
                self.typed(&name, self.made(value));
            }
        }
        // `local ok, a = pcall(require, "a")`
        if let (Node::Merge(targets), Some((callee, [Expr { node: Node::Name(given), .. }, Expr { node: Node::Text(module), .. }]))) =
            (&target.node, called(value))
        {
            if let Some(name) = targets.get(1).and_then(path).filter(|_| callee == "pcall" && given == "require") {
                self.import(expr.line, module, "", &name);
                self.modules.insert(name, module.clone());
            }
        }
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), false);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, path(target)) {
            (_, Some(path)) => names.push(path),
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

fn params_of(routine: &Routine) -> Vec<String> {
    let mut names = Vec::new();
    routine.params.iter().for_each(|param| param.names(&mut names));
    names
}

/// Records `key -> target` unless `key` is bound to more than one target.
fn record_unique(map: &mut BTreeMap<String, Option<String>>, key: String, target: &str) {
    let slot = map.entry(key).or_insert_with(|| Some(target.to_string()));
    if slot.as_deref() != Some(target) {
        *slot = None;
    }
}
