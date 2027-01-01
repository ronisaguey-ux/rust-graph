//! What a Visual Basic program records: one writer for both readers.

use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use super::vbnet_tree::{Expr, Node, Routine, Try, Type};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;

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
    /// Public `Module` names declared in this file: their members are callable
    /// bare across VB files.
    modules: Vec<String>,
    /// Reusable scratch buffer for formatting event JSON without per-event allocations.
    buf: String,
}

/// True for a word that turns its first argument into another type.
fn push_quoted(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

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
            modules: Vec::new(),
            buf: String::with_capacity(128),
        };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        let vars = &mut writer.sink.facts().vars;
        vars.extend(known);
        for module in writer.modules {
            vars.push((format!("module {module}"), module));
        }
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
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{},{value}]", expr.line);
                self.sink.event(&self.buf);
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
            self.buf.clear();
            let _ = write!(self.buf, "[\"x\",{line},{value}]");
            self.sink.event(&self.buf);
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.buf.push(',');
            }
            push_quoted(&mut self.buf, name);
        }
        let _ = write!(self.buf, "],{value},{}]", u8::from(weak));
        self.sink.event(&self.buf);
    }

    fn merge(&mut self, expr: &Expr) -> String {
        match &expr.node {
            Node::Constant => return "0".to_string(),
            Node::Name(name) => return atom(name),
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

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)]) {
        for (at, (test, arm)) in arms.iter().enumerate() {
            if at > 0 {
                self.sink.event("[\"e\"]");
            }
            match test {
                Some(test) => self.plain(test),
                None if at > 0 => self.sink.event("[\"f\"]"),
                None => {}
            }
            if at == 0 {
                self.sink.event("[\"b\"]");
            }
            self.statement(arm);
        }
        if !arms.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn attempt(&mut self, parts: &Try) {
        self.sink.event("[\"b\"]");
        self.statement(&parts.body);
        for (error, handler) in &parts.handlers {
            self.sink.event("[\"e\"]");
            if let Some(error) = error {
                self.statement(error);
            }
            self.statement(handler);
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    /// A type holds its routines; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let bases = of.bases.iter().filter_map(Expr::path).collect();
        if of.is_module && !of.private && !of.name.is_empty() && !self.modules.contains(&of.name) {
            self.modules.push(of.name.clone());
        }
        self.sink.contain(of.name.clone(), bases, expr.line);
        self.expose(of.private);
        self.scopes.push(HashMap::new());
        // A routine may stand before the variables it uses.
        if let Node::Body(items) = &of.body.node {
            for item in items {
                if let Node::Declare(fields) = &item.node {
                    fields.iter().for_each(|field| self.note(field, true));
                }
            }
        }
        if of.is_enum {
            self.enum_members(&of.body);
        } else {
            self.statement(&of.body);
        }
        self.scopes.pop();
        self.sink.close(expr.end);
    }

    /// Records the members of an `Enum`: `Name = val` as a binding, bare `Name`
    /// as a value event (never a call).
    fn enum_members(&mut self, body: &Expr) {
        match &body.node {
            Node::Body(items) => items.iter().for_each(|item| self.enum_members(item)),
            Node::Assign(target, value, _) => {
                if let Node::Name(name) = &target.node {
                    let value = self.merge(value);
                    self.bind(std::slice::from_ref(name), &value, body.line, false);
                }
            }
            Node::Name(name) => self.effect(&atom(name), body.line),
            _ => {}
        }
    }

    /// Other files can use what was just opened unless it says otherwise.
    fn expose(&mut self, private: bool) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut().filter(|_| !private) {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, routine: &Routine, expr: &Expr) {
        let accessors: Vec<&Routine> = match &routine.body {
            Some(Expr { node: Node::Body(items), .. }) if routine.property => {
                items.iter().filter_map(|item| if let Node::Routine(inner) = &item.node { Some(&**inner) } else { None }).collect()
            }
            _ => Vec::new(),
        };
        let params: Vec<&Expr> = routine.params.iter().chain(accessors.iter().flat_map(|inner| &inner.params)).collect();
        let names = params.iter().filter_map(|param| Some(variable(param)?.0)).collect();
        let name = routine.name.clone().unwrap_or_else(|| format!("<anonymous>@{}", expr.line));
        if !routine.handles.is_empty() {
            let handler = atom(&name);
            for handle in &routine.handles {
                if let Some(event) = self.path(handle) {
                    self.bind(std::slice::from_ref(&event), &handler, handle.line, true);
                }
            }
        }
        let owner = if routine.name.is_some() { self.sink.owner() } else { String::new() };
        let around = std::mem::replace(&mut self.result, (name.clone(), false));
        self.sink.open_in(name, owner, names, expr.line);
        self.expose(routine.private);
        self.scopes.push(HashMap::new());
        for param in params {
            self.note(param, false);
            if let Node::Assign(target, value, _) = &param.node {
                let (value, mut calls) = (self.merge(value), Vec::new());
                let names: Vec<String> = self.stored(target, &mut calls).into_iter().collect();
                if value != "0" {
                    self.bind(&names, &value, param.line, true);
                }
            }
        }
        match &accessors[..] {
            [] => routine.body.iter().for_each(|body| self.statement(body)),
            // Only one of them runs.
            [first, others @ ..] => {
                let split = !others.is_empty();
                if split {
                    self.sink.event("[\"b\"]");
                }
                first.body.iter().for_each(|body| self.statement(body));
                for other in others {
                    self.sink.event("[\"e\"]");
                    other.body.iter().for_each(|body| self.statement(body));
                }
                if split {
                    self.sink.event("[\"j\"]");
                }
            }
        }
        self.scopes.pop();
        let (name, stored) = std::mem::replace(&mut self.result, around);
        if stored {
            self.buf.clear();
            let _ = write!(self.buf, "[\"r\",{},[\"n\",", expr.end);
            push_quoted(&mut self.buf, &name);
            self.buf.push_str("]]");
            self.sink.event(&self.buf);
        }
        self.sink.close(expr.end);
    }

    /// `callee(args)`: a conversion, an element or a call.
    fn applied(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let path = self.path(callee);
        match (&callee.node, path.as_deref()) {
            (Node::Name(name), _) if converts(name) => args.iter().take(1).for_each(|arg| self.value(arg, atoms)),
            // It evaluates one of them, but is no call.
            (Node::Name(name), _) if matches!(&name[..], "if" | "nameof") => {
                args.iter().for_each(|arg| self.value(arg, atoms));
            }
            (_, Some(path)) if self.is_array(path) => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.calls_in(arg, atoms));
            }
            _ => self.called(callee, args, atoms),
        }
    }

    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let path = self.path(callee);
        match (&callee.node, path) {
            (Node::Name(name), _) => self.reach(name.clone(), callee.line, "0", args, atoms),
            (Node::Member(base, name, line), path) => {
                let receiver = self.path(base).map_or_else(|| self.merge(base), |path| atom(&path));
                self.reach(path.unwrap_or_else(|| format!(".{name}")), *line, &receiver, args, atoms);
            }
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
            }
        }
    }

    fn reach(&mut self, path: String, line: u32, receiver: &str, args: &[Expr], atoms: &mut Vec<String>) {
        let index = self.sink.call(path, line);
        let mut buf = String::with_capacity(16 + receiver.len() + args.len() * 12);
        let _ = write!(buf, "[\"c\",{index},{receiver},[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                buf.push(',');
            }
            buf.push_str(&self.argument(arg));
        }
        buf.push_str("]]");
        atoms.push(buf);
    }

    /// `value`, `name:=value`
    fn argument(&mut self, arg: &Expr) -> String {
        match &arg.node {
            Node::Named(name, value) => {
                let value = self.merge(value);
                name.path().map_or(value.clone(), |name| format!("[\"k\",{},{value}]", quoted(&name)))
            }
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, line: u32, target: &Expr, value: &Expr, keeps: bool) {
        let value = self.merge(value);
        let mut calls = Vec::new();
        let name = self.stored(target, &mut calls);
        self.effect(&merged(calls), line);
        let whole = matches!(target.node, Node::Typed(..)) || self.path(target).is_some();
        self.result.1 |= name.as_ref() == Some(&self.result.0);
        let names: Vec<String> = name.into_iter().collect();
        self.bind(&names, &value, line, keeps || !whole);
    }

    /// The name an assignment stores into: `a.b` for `a(1).b(2)`. The calls
    /// made to get there are written to `calls`; the last brackets pick an
    /// element.
    fn stored(&mut self, target: &Expr, calls: &mut Vec<String>) -> Option<String> {
        match &target.node {
            Node::Typed(inner, _) => self.stored(inner, calls),
            Node::Call(base, args) | Node::Array(base, args) => {
                args.iter().for_each(|arg| self.calls_in(arg, calls));
                self.stored(base, calls)
            }
            Node::Member(base, ..) if self.path(base).is_none() => {
                self.calls_in(base, calls);
                self.around(target)
            }
            _ => {
                let path = self.path(target);
                if path.is_none() {
                    self.calls_in(target, calls);
                }
                path
            }
        }
    }

    /// The path of `a(1).b`, without its brackets.
    fn around(&self, target: &Expr) -> Option<String> {
        match &target.node {
            Node::Member(base, name, _) => Some(format!("{}.{name}", self.around(base)?)),
            Node::Call(base, _) | Node::Array(base, _) => self.around(base),
            _ => self.path(target),
        }
    }
}
