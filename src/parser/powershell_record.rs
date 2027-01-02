//! What a PowerShell program records: one writer for both readers.
//!
//! A script block that is given to a command runs where it stands: on what
//! comes in through the `|` as `$_`, and on the arguments that go with it as its
//! parameters. Only one that is stored under a name is a function. What a
//! function does last is what it results in; a method has to say so.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::fortran::merged;
use super::perl_tree::{uses, TOPIC};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The class of each name that is declared with one or holds what a
    /// constructor made: none if it is not the same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The element class of each typed array or generic collection variable:
    /// none if it is not the same in all of the file.
    elements: BTreeMap<String, Option<String>>,
    /// What `Export-ModuleMember` names, if it names all of it.
    shown: Option<HashSet<String>>,
    /// The class around what is read.
    class: String,
    /// What the block being read ends in. None in a function.
    ends: Option<Vec<String>>,
    /// What the `return`s of the block being read have handed on. None in a
    /// function.
    handed: Option<Vec<String>>,
}

/// True for a block of one value, which needs no block of its own.
fn is_value(body: &[Expr]) -> bool {
    match body {
        [] => true,
        [only] => matches!(
            only.node,
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Instance(..)
        ),
        _ => false,
    }
}

fn is_text(expr: &Expr, text: &str) -> bool {
    matches!(&expr.node, Node::Text(found) if found == text)
}

/// The functions that `Export-ModuleMember` names. False if one is not known.
fn exported(expr: &Expr, found: &mut Option<HashSet<String>>) -> bool {
    if let Node::Call(callee, args) = &expr.node {
        if matches!(&callee.node, Node::Name(name) if name == "export-modulemember") {
            let of = args.iter().find_map(|arg| match &arg.node {
                Node::Pair(key, value) if matches!(&key.node, Node::Text(k) if !k.is_empty() && "function".starts_with(k.as_str())) => {
                    Some(&**value)
                }
                Node::Pair(..) => None,
                _ => Some(arg),
            });
            let names = match of {
                Some(Expr { node: Node::Merge(names), .. }) => &names[..],
                Some(one) => std::slice::from_ref(one),
                None => {
                    if args.iter().any(|arg| matches!(&arg.node, Node::Pair(key, _) if matches!(key.node, Node::Constant))) {
                        return false;
                    }
                    found.get_or_insert_with(HashSet::new);
                    return true;
                }
            };
            let texts = names.iter().filter_map(|name| match &name.node {
                Node::Text(name) if !name.contains('*') => Some(name.to_ascii_lowercase()),
                _ => None,
            });
            let texts: Vec<String> = texts.collect();
            let known = texts.len() == names.len();
            found.get_or_insert_with(HashSet::new).extend(texts);
            return known;
        }
    }
    let mut known = true;
    expr.node.each(&mut |inner| known = known && exported(inner, found));
    known
}

/// The function that `$f = { ... }` declares.
fn defined<'e>(target: &Expr, value: &'e Expr) -> Option<(String, &'e Routine)> {
    match (&target.node, &value.node) {
        (Node::Name(name) | Node::Declared(_, name), Node::Routine(routine)) if routine.name.is_none() && name != TOPIC => {
            Some((name.clone(), routine))
        }
        _ => None,
    }
}

/// The element class of an array `[T[]]` or generic collection `[List[T]]`.
fn element_of(expr: &Expr) -> Option<&str> {
    let Node::Instance(_, items) = &expr.node else { return None };
    match items.as_slice() {
        [Expr { node: Node::Text(elem), .. }] if !elem.is_empty() => Some(elem.as_str()),
        _ => None,
    }
}

/// The class of what `[A]::new()` and `New-Object A` make.
fn made(value: &Expr) -> Option<String> {
    let Node::Call(callee, _) = &value.node else { return None };
    matches!(callee.node, Node::Instance(..)).then(|| callee.path()).flatten()
}

/// The element class of what `[List[T]]::new()` and `New-Object List[T]` make.
fn made_element(value: &Expr) -> Option<&str> {
    let Node::Call(callee, _) = &value.node else { return None };
    element_of(callee)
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

/// Where `a[0].b` stores into, and whether an index picks a part of it.
fn place(target: &Expr) -> Option<(String, bool)> {
    match &target.node {
        Node::Index(base, _) => Some((place(base)?.0, true)),
        Node::Member(base, field, _) => place(base).map(|(path, weak)| (format!("{path}.{field}"), weak)),
        _ => target.path().map(|path| (path, false)),
    }
}

fn params_of(routine: &Routine) -> Vec<String> {
    let mut names = Vec::new();
    routine.params.iter().for_each(|param| param.names(&mut names));
    names
}

/// True when the block reads what it works on.
fn reads(block: &Routine) -> bool {
    block.body.iter().any(|item| uses(item, TOPIC))
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut shown = None;
        let known = exported(program, &mut shown);
        let shown = shown.filter(|_| known);
        let mut writer = Writer { sink, types: BTreeMap::new(), elements: BTreeMap::new(), shown, class: String::new(), ends: None, handed: None };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        if let Some(known) = self.types.get_mut(name) {
            if known.as_deref() != Some(class.as_str()) {
                *known = None;
            }
        } else {
            self.types.insert(name.to_string(), Some(class));
        }
    }

    fn typed_element(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        if let Some(known) = self.elements.get_mut(name) {
            if known.as_deref() != Some(class.as_str()) {
                *known = None;
            }
        } else {
            self.elements.insert(name.to_string(), Some(class));
        }
    }

    fn value_type(&self, value: &Expr) -> Option<String> {
        match &value.node {
            Node::Index(base, _) => base.path().and_then(|path| self.elements.get(&path)?.clone()),
            Node::Name(_) | Node::Member(..) => value.path().and_then(|path| self.types.get(&path)?.clone()),
            _ => None,
        }
    }

    fn value_element(&self, value: &Expr) -> Option<String> {
        match &value.node {
            Node::Name(_) | Node::Member(..) => value.path().and_then(|path| self.elements.get(&path)?.clone()),
            _ => None,
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Case(params) => self.params(params),
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.statement(arm)),
            Node::Try(parts) => self.attempt(parts, |writer, body| writer.statement(body)),
            Node::While(test, body) => self.turn(test, body, |writer, body| writer.statement(body)),
            Node::Return(value) => self.hand_on(value.as_deref(), expr.line),
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Routine(routine) if routine.name.is_some() => {
                self.define(routine.name.clone().unwrap_or_default(), routine, expr);
            }
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => modules.iter().for_each(|module| self.import(module, expr.line)),
            _ => {
                let value = self.merge(expr);
                self.effect(&value, expr.line);
            }
        }
    }

    fn import(&mut self, Module { path, open, .. }: &Module, line: u32) {
        let one = Import { line, module: path.clone(), kind: IMPORT_MODULE, ..Import::default() };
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
            Node::Body(items) => self.ending(items),
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.last(arm)),
            Node::Try(parts) => self.attempt(parts, |writer, body| writer.last(body)),
            Node::While(test, body) => self.turn(test, body, |writer, body| writer.last(body)),
            Node::Routine(routine) if routine.name.is_none() => self.result(expr),
            Node::Name(_) | Node::Declared(..) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Instance(..) => {
                self.result(expr);
            }
            _ => self.statement(expr),
        }
    }

    /// `begin`, `process` and `end` hand on what each of them ends in.
    fn ending(&mut self, items: &[Expr]) {
        if items.len() > 1 && items.iter().all(|item| matches!(item.node, Node::Body(_))) {
            items.iter().for_each(|item| self.last(item));
        } else if let Some((last, items)) = items.split_last() {
            items.iter().for_each(|item| self.statement(item));
            self.last(last);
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
        let mut out = String::with_capacity(24 + value.len() + names.len() * 12);
        let _ = write!(out, "[\"a\",{line},[");
        for (at, name) in names.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            out.push_str(&quoted(name));
        }
        let _ = write!(out, "],{value},{}]", u8::from(weak));
        self.sink.event(&out);
    }

    /// Binds `names`, and gives what stands for `value` from then on: a call is
    /// written once, so what it results in goes by a name.
    fn share(&mut self, names: &[String], value: String, line: u32) -> String {
        let Some(name) = names.first() else { return value };
        self.bind(names, &value, line, false);
        if value.contains("[\"c\"") { atom(name) } else { value }
    }

    fn merge(&mut self, expr: &Expr) -> String {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Case(_) => return "0".to_string(),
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
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(name) | Node::Declared(_, name) => atoms.push(atom(name)),
            Node::Instance(_, items) | Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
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
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, expr.line, atoms),
            Node::Body(_) | Node::Branch(_) | Node::While(..) | Node::Try(_) => {
                let around = self.ends.replace(Vec::new());
                self.last(expr);
                atoms.extend(std::mem::replace(&mut self.ends, around).unwrap_or_default());
            }
            Node::Routine(_) | Node::Type(_) | Node::Return(_) | Node::Import(_) => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn turn(&mut self, test: &Expr, body: &Expr, read: impl Fn(&mut Self, &Expr)) {
        self.statement(test);
        self.sink.event("[\"b\"]");
        read(self, body);
        self.sink.event("[\"j\"]");
    }

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)], read: impl Fn(&mut Self, &Expr)) {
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
            read(self, arm);
        }
        if !arms.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn attempt(&mut self, parts: &Try, read: impl Fn(&mut Self, &Expr)) {
        self.sink.event("[\"b\"]");
        read(self, &parts.body);
        for (name, handler) in &parts.handlers {
            self.sink.event("[\"e\"]");
            if let Some(name) = name {
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            read(self, handler);
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    /// A class holds its methods; the values its members start with belong
    /// around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let bases = of.bases.iter().filter_map(Expr::path).collect();
        let name = of.name.clone().unwrap_or_default();
        self.sink.contain(name.clone(), bases, expr.line);
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
        let around = std::mem::replace(&mut self.class, name);
        for item in &of.body {
            let field = match &item.node {
                Node::Assign(field, ..) => &field.node,
                node => node,
            };
            if let Node::Declared(of, name) = field {
                let key = format!("self.{name}");
                self.typed(&key, of.as_deref().and_then(Expr::path));
                self.typed_element(&key, of.as_deref().and_then(element_of).map(str::to_string));
            }
            if !matches!(item.node, Node::Declared(..)) {
                self.statement(item);
            }
        }
        self.class = around;
        self.sink.close(expr.end);
    }

    /// All is seen from outside but what a module keeps to itself.
    fn expose(&mut self, name: &str) {
        let hidden = self.class.is_empty() && self.shown.as_ref().is_some_and(|shown| !shown.contains(name));
        if let Some(symbol) = self.sink.facts().symbols.last_mut().filter(|_| !hidden) {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, name: String, routine: &Routine, expr: &Expr) {
        let (handed, ends) = (self.handed.take(), self.ends.take());
        let owner = if routine.silent { self.class.clone() } else { String::new() };
        self.sink.open_in(name.clone(), owner, params_of(routine), expr.line);
        self.expose(&name);
        self.params(&routine.params);
        self.run(routine);
        self.sink.close(expr.end);
        (self.handed, self.ends) = (handed, ends);
    }

    fn run(&mut self, routine: &Routine) {
        match routine.silent {
            true => routine.body.iter().for_each(|item| self.statement(item)),
            false => self.ending(&routine.body),
        }
    }

    /// The types and the defaults of parameters, and the code that checks them.
    fn params(&mut self, params: &[Expr]) {
        for param in params {
            let (target, value) = match &param.node {
                Node::Assign(target, value, _) => (&**target, Some(value)),
                _ => (param, None),
            };
            let Node::Declared(of, name) = &target.node else {
                self.statement(param);
                continue;
            };
            self.typed(name, of.as_deref().and_then(Expr::path));
            self.typed_element(name, of.as_deref().and_then(element_of).map(str::to_string));
            if let Some(value) = value {
                let value = self.merge(value);
                if value != "0" {
                    self.bind(std::slice::from_ref(name), &value, param.line, true);
                }
            }
        }
    }

    /// A block, where it is written.
    fn closure(&mut self, routine: &Routine, line: u32, atoms: &mut Vec<String>) {
        self.worked(routine, &[], "0", line, atoms);
    }

    /// A block that runs where it is written, with `value` in `names`.
    fn worked(&mut self, routine: &Routine, names: &[String], value: &str, line: u32, atoms: &mut Vec<String>) {
        let alone = is_value(&routine.body);
        if !alone {
            self.sink.event("[\"b\"]");
        }
        if !names.is_empty() {
            self.bind(names, value, line, false);
        }
        let handed = self.handed.replace(Vec::new());
        let ends = self.ends.replace(Vec::new());
        self.params(&routine.params);
        self.run(routine);
        atoms.extend(std::mem::replace(&mut self.handed, handed).unwrap_or_default());
        atoms.extend(std::mem::replace(&mut self.ends, ends).unwrap_or_default());
        if !alone {
            self.sink.event("[\"j\"]");
        }
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match (&callee.node, callee.path()) {
            (Node::Member(base, name, line), path) => {
                let receiver = match (&base.node, base.path()) {
                    (Node::Instance(..), Some(path)) => atom(&path),
                    _ => self.merge(base),
                };
                (path.unwrap_or_else(|| format!(".{name}")), receiver, *line)
            }
            (_, Some(path)) => (path, "0".to_string(), callee.line),
            // `& { param($a) ... } b`
            (Node::Routine(routine), _) => {
                let values: Vec<String> = args.iter().map(|arg| self.merge(arg)).collect();
                let given = merged(values.into_iter().filter(|value| value != "0").collect());
                let names = params_of(routine);
                if names.is_empty() {
                    self.effect(&given, callee.line);
                }
                return self.worked(routine, &names, &given, callee.line, atoms);
            }
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let values = self.arguments(args, origin(callee));
        let cap = 20 + receiver.len() + values.iter().map(|v| v.len() + 1).sum::<usize>();
        let mut out = String::with_capacity(cap);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        for (at, value) in values.iter().enumerate() {
            if at > 0 {
                out.push(',');
            }
            out.push_str(value);
        }
        out.push_str("]]");
        atoms.push(out);
    }

    /// What a command is given. The blocks among it run last, on the rest.
    fn arguments(&mut self, args: &[Expr], origin: Option<String>) -> Vec<String> {
        let given = |arg: &'_ Expr| match &arg.node {
            Node::Pair(_, value) => matches!(value.node, Node::Routine(_)),
            node => matches!(node, Node::Routine(_)),
        };
        if !args.iter().any(given) {
            return args
                .iter()
                .map(|arg| {
                    let value = self.merge(arg);
                    match &arg.node {
                        Node::Pair(key, _) => match &key.node {
                            Node::Text(name) => format!("[\"k\",{},{value}]", quoted(name)),
                            _ => value,
                        },
                        _ => value,
                    }
                })
                .collect();
        }
        let mut values: Vec<String> = args.iter().map(|arg| if given(arg) { String::new() } else { self.merge(arg) }).collect();
        let find = |wanted: &dyn Fn(&Expr) -> bool| args.iter().position(|arg| matches!(&arg.node, Node::Pair(key, _) if wanted(key)));
        let input = find(&|key| matches!(key.node, Node::Constant));
        let list = find(&|key| is_text(key, "argumentlist")).or(input);
        let topic = [TOPIC.to_string()];
        let mut from = origin.map_or_else(|| "0".to_string(), |origin| atom(&origin));
        for (at, arg) in args.iter().enumerate().filter(|(_, arg)| given(arg)) {
            let block = match &arg.node {
                Node::Pair(_, value) => &value.node,
                node => node,
            };
            let Node::Routine(block) = block else { continue };
            let names = params_of(block);
            if let Some(list) = list.filter(|_| !names.is_empty()) {
                values[list] = self.share(&names, std::mem::take(&mut values[list]), arg.line);
            }
            if let Some(input) = input {
                if reads(block) && values[input].contains("[\"c\"") {
                    values[input] = self.share(&topic, std::mem::take(&mut values[input]), arg.line);
                }
                from = values[input].clone();
            }
            let mut atoms = Vec::new();
            let topic = &topic[..usize::from(reads(block) && from != atom(TOPIC))];
            self.worked(block, topic, &from, arg.line, &mut atoms);
            values[at] = merged(atoms);
        }
        for (arg, value) in args.iter().zip(values.iter_mut()) {
            if let Node::Pair(key, _) = &arg.node {
                if let Node::Text(name) = &key.node {
                    *value = format!("[\"k\",{},{value}]", quoted(name));
                }
            }
        }
        values
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        if let Some((name, routine)) = defined(target, value).filter(|_| !reads) {
            return self.define(name, routine, expr);
        }
        let made_type = made(value);
        let made_elem = made_element(value).map(str::to_string);
        let value_type = self.value_type(value);
        let value_elem = self.value_element(value);
        let walk_elem = match (&target.node, &value.node) {
            (Node::Merge(targets), Node::Merge(items)) if targets.len() == 1 && items.len() == 1 => {
                items[0].path().and_then(|path| self.elements.get(&path)?.clone())
            }
            _ => None,
        };
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        let (of, elem) = match &target.node {
            Node::Declared(Some(of), _) => (of.path(), element_of(of).map(str::to_string)),
            _ if !weak => (made_type.or(walk_elem).or(value_type), made_elem.or(value_elem)),
            _ => (None, None),
        };
        if let [name] = names.as_slice() {
            if name != TOPIC {
                self.typed(name, of);
                self.typed_element(name, elem);
            }
        }
        self.bind(&names, &value, expr.line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, place(target)) {
            (Node::Declared(_, name), _) => names.push(name.clone()),
            (_, Some((path, part))) => {
                *weak |= part;
                names.push(path);
                self.picked(target, calls);
            }
            (Node::Merge(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            // `$a = $b = c`
            (Node::Assign(inner, value, reads), _) => {
                self.assign(target, inner, value, *reads);
                self.targets(inner, names, calls, weak);
            }
            _ => self.calls_in(target, calls),
        }
    }

    /// The calls in the indexes of `a[b()].c[d()]`.
    fn picked(&mut self, base: &Expr, calls: &mut Vec<String>) {
        match &base.node {
            Node::Member(base, ..) => self.picked(base, calls),
            Node::Index(base, inner) => {
                self.picked(base, calls);
                inner.iter().for_each(|inner| self.calls_in(inner, calls));
            }
            _ => {}
        }
    }
}
