//! What a MATLAB program records: one writer for both readers.
//!
//! `a (1)` calls `a` unless something in the function around it gives `a` a
//! value, and `a.b (1)` calls `b` unless `b` is a property or a field the file
//! stores into. A name alone is called where it is a statement (`hold on`) or a
//! function of the same file.
//!
//! The object of a method is `self`, whatever its first parameter is called: so
//! is what a constructor returns. `grow (obj, 1)` is `obj.grow (1)` if `grow` is
//! a method, as both are written. What a function hands on is what its outputs
//! hold at the end.

use super::d_tree::{Expr, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use std::collections::{BTreeMap, HashSet};

/// What the names of the file stand for, wherever it says so.
#[derive(Default)]
struct Names {
    functions: HashSet<String>,
    methods: HashSet<String>,
    /// The properties, and the fields that something is stored into.
    fields: HashSet<String>,
}

impl Names {
    fn learn(&mut self, expr: &Expr, class: bool) {
        match &expr.node {
            Node::Routine(routine) => {
                if let Some(name) = &routine.name {
                    let of = if class { &mut self.methods } else { &mut self.functions };
                    of.insert(name.clone());
                }
                return expr.node.each(&mut |inner| self.learn(inner, false));
            }
            Node::Type(of) => {
                each_member(of, |member| match &member.node {
                    Node::Declared(_, name) => drop(self.fields.insert(name.clone())),
                    Node::Assign(target, ..) => self.fields.extend(target_name(target).map(str::to_string)),
                    _ => {}
                });
                return expr.node.each(&mut |inner| self.learn(inner, true));
            }
            Node::Assign(target, ..) => self.store(target),
            _ => {}
        }
        let class = class && matches!(expr.node, Node::Body(_));
        expr.node.each(&mut |inner| self.learn(inner, class));
    }

    /// Each name after a dot in what is stored into.
    fn store(&mut self, target: &Expr) {
        match &target.node {
            Node::Merge(items) => items.iter().for_each(|item| self.store(item)),
            Node::Call(base, _) | Node::Index(base, _) => self.store(base),
            Node::Member(base, name, _) => {
                self.fields.insert(name.clone());
                self.store(base);
            }
            _ => {}
        }
    }
}

/// What the blocks of a class declare.
fn each_member<'a>(of: &'a Type, mut see: impl FnMut(&'a Expr)) {
    let blocks = of.body.iter().flat_map(|body| match &body.node {
        Node::Body(blocks) => blocks.as_slice(),
        _ => std::slice::from_ref(body),
    });
    for block in blocks {
        match &block.node {
            Node::Body(members) => members.iter().for_each(&mut see),
            _ => see(block),
        }
    }
}

fn target_name(target: &Expr) -> Option<&str> {
    match &target.node {
        Node::Declared(_, name) | Node::Name(name) => Some(name),
        _ => None,
    }
}

/// The names that what is stored into begins with: `a` for `a(1).b`.
fn roots(target: &Expr, names: &mut HashSet<String>) {
    match &target.node {
        Node::Merge(items) => items.iter().for_each(|item| roots(item, names)),
        Node::Call(base, _) | Node::Index(base, _) | Node::Member(base, ..) => roots(base, names),
        _ => names.extend(target_name(target).map(str::to_string)),
    }
}

/// The names that get a value in a function, without those of the functions in
/// it.
fn assigned(expr: &Expr, names: &mut HashSet<String>) {
    match &expr.node {
        Node::Routine(_) | Node::Type(_) => return,
        Node::Declared(_, name) => drop(names.insert(name.clone())),
        Node::Assign(target, ..) => roots(target, names),
        Node::Try(parts) => names.extend(parts.handlers.iter().filter_map(|(name, _)| name.clone())),
        _ => {}
    }
    expr.node.each(&mut |inner| assigned(inner, names));
}

fn declared(items: &[Expr]) -> Vec<String> {
    let mut names = Vec::new();
    items.iter().for_each(|item| item.names(&mut names));
    names
}

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    names: Names,
    /// The variables of the functions around what is read, the innermost last.
    scopes: Vec<HashSet<String>>,
    /// How many functions are around what is read.
    within: u32,
    /// What the object of the method that is read is called.
    receiver: Option<String>,
    /// What the function that is read results in.
    outputs: Vec<String>,
    /// The class each name is an object of: none if it is not the same in all of
    /// the file.
    types: BTreeMap<String, Option<String>>,
    /// The names something is called on.
    objects: HashSet<String>,
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let (mut names, mut scope) = (Names::default(), HashSet::new());
        names.learn(program, false);
        assigned(program, &mut scope);
        let mut writer = Writer {
            sink,
            names,
            scopes: vec![scope],
            within: 0,
            receiver: None,
            outputs: Vec::new(),
            types: BTreeMap::new(),
            objects: HashSet::new(),
        };
        writer.statement(program);
        let Writer { sink, types, objects, .. } = writer;
        let known = types.into_iter().filter(|(name, _)| objects.contains(name)).filter_map(|(name, class)| Some((name, class?)));
        sink.facts().vars.extend(known);
    }

    fn is_variable(&self, name: &str) -> bool {
        self.scopes.iter().any(|scope| scope.contains(name))
    }

    fn is_receiver(&self, name: &str) -> bool {
        self.receiver.as_deref() == Some(name)
    }

    /// `name`, or `self` for the object of the method.
    fn own<'a>(&self, name: &'a str) -> &'a str {
        if self.is_receiver(name) { "self" } else { name }
    }

    fn path(&self, expr: &Expr) -> Option<String> {
        match &expr.node {
            Node::Name(name) | Node::Declared(_, name) => Some(self.own(name).to_string()),
            Node::Member(base, name, _) => Some(format!("{}.{name}", self.path(base)?)),
            _ => None,
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms),
            Node::Try(parts) => self.attempt(parts),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(_) => self.hand_on(expr.line),
            Node::Assign(target, value, reads) => self.assign(expr.line, target, value, *reads),
            Node::Routine(routine) if routine.name.is_some() => self.define(routine, expr, None),
            Node::Type(of) => self.contain(of, expr),
            Node::Declared(..) => {}
            _ => {
                let mut atoms = Vec::new();
                self.ran(expr, &mut atoms);
                self.effect(&merged(atoms), expr.line);
            }
        }
    }

    /// The value of a statement or of a function without a name: a name alone
    /// calls what it names.
    fn ran(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let calls = match &expr.node {
            Node::Name(name) => !self.is_variable(name),
            Node::Member(_, name, _) => self.path(expr).is_some() && !self.names.fields.contains(name),
            _ => false,
        };
        if calls {
            self.called(expr, &[], atoms);
        } else {
            self.value(expr, atoms);
        }
    }

    fn plain(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    /// What the outputs hold where a function ends.
    fn hand_on(&mut self, line: u32) {
        let atoms = self.outputs.iter().map(|name| atom(self.own(name))).collect();
        self.sink.event(&format!("[\"r\",{line},{}]", merged(atoms)));
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        match names {
            [] => self.effect(value, line),
            [one] => self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", quoted(one), u8::from(weak))),
            _ => {
                let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
                self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", names.join(","), u8::from(weak)));
            }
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
            Node::Constant | Node::Text(_) => {}
            Node::Name(name) if self.names.functions.contains(name) && !self.is_variable(name) => self.called(expr, &[], atoms),
            // `obj.area`, where `area` is a method.
            Node::Member(_, name, _) if self.names.methods.contains(name) && !self.names.fields.contains(name) => self.called(expr, &[], atoms),
            Node::Name(name) | Node::Declared(_, name) => atoms.push(atom(self.own(name))),
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match self.path(expr) {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, atoms),
            Node::Instance(base, _) => atoms.extend(self.path(base).map(|path| atom(&path))),
            Node::Index(base, inner) => self.picked(base, inner, atoms),
            Node::Pair(_, value) => self.value(value, atoms),
            Node::Assign(target, value, reads) => {
                self.assign(expr.line, target, value, *reads);
                atoms.extend(self.path(target).map(|path| atom(&path)));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, "0", expr.line, atoms),
            _ => self.statement(expr),
        }
    }

    /// `base(inner)`: an index picks an element, so it is not the value read;
    /// the calls in it still run.
    fn picked(&mut self, base: &Expr, inner: &[Expr], atoms: &mut Vec<String>) {
        self.value(base, atoms);
        inner.iter().for_each(|inner| self.calls_in(inner, atoms));
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Text(_) => return,
            Node::Name(name) if !self.names.functions.contains(name) || self.is_variable(name) => return,
            _ => {}
        }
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
        for (name, handler) in &parts.handlers {
            self.sink.event("[\"e\"]");
            if let Some(name) = name {
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            self.statement(handler);
        }
        self.sink.event("[\"j\"]");
    }

    /// A class holds its functions; the defaults of its properties are read
    /// around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let name = of.name.clone().unwrap_or_default();
        let bases = of.bases.iter().filter_map(|base| self.path(base)).collect();
        self.sink.contain(name.clone(), bases, expr.line);
        each_member(of, |member| match &member.node {
            Node::Routine(routine) => self.define(routine, member, Some(&name)),
            Node::Assign(property, value, _) => {
                if let Some(property) = target_name(property) {
                    self.typed(&format!("self.{property}"), value);
                }
                self.plain(value);
            }
            _ => self.statement(member),
        });
        self.sink.close(expr.end);
    }

    /// Writes a function, or a method of `class`.
    fn define(&mut self, routine: &Routine, expr: &Expr, class: Option<&str>) {
        let name = routine.name.clone().unwrap_or_default();
        let results = routine.body.first().map_or_else(Vec::new, |results| declared(std::slice::from_ref(results)));
        let params = declared(&routine.params);
        let mut scope = HashSet::new();
        routine.params.iter().chain(&routine.body).for_each(|item| assigned(item, &mut scope));
        let receiver = class.and_then(|class| match () {
            () if name == class => results.first().cloned(),
            () if routine.silent => None,
            () => params.first().cloned(),
        });
        // Only a function in another one sees the variables around it.
        let around = (self.within == 0).then(|| std::mem::take(&mut self.scopes));
        let receiver = if class.is_some() || self.within == 0 { std::mem::replace(&mut self.receiver, receiver) } else { self.receiver.clone() };
        let outputs = std::mem::replace(&mut self.outputs, results);
        self.scopes.push(scope);
        self.within += 1;
        let params = params.iter().map(|param| self.own(param).to_string()).collect();
        let owner = self.sink.owner();
        self.sink.open_in(name, owner, params, expr.line);
        routine.params.iter().chain(&routine.body[1..]).for_each(|item| self.statement(item));
        if !self.outputs.is_empty() {
            self.hand_on(expr.end);
        }
        self.sink.close(expr.end);
        self.within -= 1;
        self.scopes.pop();
        (self.receiver, self.outputs) = (receiver, outputs);
        if let Some(around) = around {
            self.scopes = around;
        }
    }

    /// `@(params) value`, where it is written. `from` is what it is given.
    fn closure(&mut self, routine: &Routine, from: &str, line: u32, atoms: &mut Vec<String>) {
        self.sink.event("[\"b\"]");
        let params = declared(&routine.params);
        let hidden = params.iter().any(|param| self.is_receiver(param)).then(|| self.receiver.take());
        if !params.is_empty() {
            self.bind(&params, from, line, false);
        }
        self.scopes.push(params.into_iter().collect());
        routine.body.iter().for_each(|value| self.ran(value, atoms));
        self.scopes.pop();
        if let Some(receiver) = hidden {
            self.receiver = receiver;
        }
        self.sink.event("[\"j\"]");
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, mut args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) if !self.is_variable(name) => match args.first().and_then(|first| target_name(first)) {
                Some(object) if self.names.methods.contains(name) && self.is_receiver(object) => {
                    args = &args[1..];
                    (format!("self.{name}"), atom("self"), callee.line)
                }
                _ => (name.clone(), "0".to_string(), callee.line),
            },
            Node::Member(base, name, line) if !self.names.fields.contains(name) => {
                self.objects.extend(self.path(base));
                let receiver = self.merge(base);
                (self.path(callee).unwrap_or_else(|| format!(".{name}")), receiver, *line)
            }
            // `obj@base (a)` makes the base of `obj`, and `f@base (a)` calls the `f` of it.
            Node::Instance(base, method) if !method.is_empty() => {
                let base = self.path(base).unwrap_or_default();
                match method.first().and_then(|method| target_name(method)) {
                    Some(method) if !self.is_receiver(method) => (format!("{base}.{method}"), "0".to_string(), callee.line),
                    _ => (base, "0".to_string(), callee.line),
                }
            }
            _ => return self.picked(callee, args, atoms),
        };
        let index = self.sink.call(path, line);
        // A function is given what is passed along with it.
        let from = merged(args.iter().filter_map(|arg| self.path(arg)).map(|path| atom(&path)).collect());
        let values: Vec<String> = args.iter().map(|arg| self.argument(arg, &from)).collect();
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", values.join(",")));
    }

    /// `value`, `name = value`
    fn argument(&mut self, arg: &Expr, from: &str) -> String {
        match &arg.node {
            Node::Routine(routine) => {
                let mut atoms = Vec::new();
                self.closure(routine, from, arg.line, &mut atoms);
                merged(atoms)
            }
            Node::Pair(key, value) => {
                let value = self.merge(value);
                format!("[\"k\",{},{value}]", quoted(target_name(key).unwrap_or_default()))
            }
            _ => self.merge(arg),
        }
    }

    /// `name` is an object of the class that `value` calls, if that is one.
    fn typed(&mut self, name: &str, value: &Expr) {
        let class = match &value.node {
            Node::Call(callee, _) if !matches!(&callee.node, Node::Name(name) if self.is_variable(name)) => self.path(callee),
            _ => None,
        };
        let Some(class) = class.filter(|class| !class.starts_with("self.")) else { return };
        let known = self.types.entry(name.to_string()).or_insert_with(|| Some(class.clone()));
        if known.as_ref() != Some(&class) {
            *known = None;
        }
    }

    fn assign(&mut self, line: u32, target: &Expr, value: &Expr, reads: bool) {
        if let Some(name) = self.path(target) {
            self.typed(&name, value);
        }
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), line);
        self.bind(&names, &value, line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, self.path(target)) {
            (_, Some(path)) => names.push(path),
            (Node::Merge(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            (Node::Index(base, inner) | Node::Call(base, inner), _) => {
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
