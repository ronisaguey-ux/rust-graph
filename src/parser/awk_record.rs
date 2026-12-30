//! What an Awk program records: one writer for both readers.
//!
//! The line that is being read is `$0`, and its fields are what is in it. Some
//! functions store into what they are given: `split(a, b)` binds `b`.

use std::collections::HashMap;

use super::d_tree::{Expr, Node, Routine, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// Names whose current value is known to be a string literal, for `@f()`.
    strings: HashMap<String, String>,
}

/// What an expression stores into, and whether that is only a part of it.
fn place(expr: &Expr) -> Option<(String, bool)> {
    match &expr.node {
        Node::Index(base, _) => place(base).map(|(path, _)| (path, true)),
        _ => expr.path().map(|path| (path, false)),
    }
}

/// What the function `name` stores into, and whether some of what it held
/// stays. `split` and `patsplit` may also bind a 4th `seps` array.
fn stored(name: &str, args: &[Expr]) -> Option<((String, bool), Option<(String, bool)>)> {
    let (at, keeps) = match name {
        "split" | "patsplit" => {
            let first = args.get(1).and_then(place);
            let second = args.get(3).and_then(place);
            return match (first, second) {
                (Some((p1, w1)), Some((p2, w2))) if p1 == p2 => Some(((p1, w1 || w2), None)),
                (Some(first), second) => Some((first, second)),
                (None, Some(second)) => Some((second, None)),
                (None, None) => None,
            };
        }
        "match" => (2, false),
        "asort" | "asorti" => (usize::from(args.len() > 1), args.len() < 2),
        "sub" | "gsub" => (2, true),
        _ => return None,
    };
    let target = match args.get(at) {
        Some(arg) => place(arg).map(|(path, part)| (path, keeps || part)),
        None => (keeps && at == 2).then(|| ("$0".to_string(), true)),
    };
    target.map(|first| (first, None))
}

/// The call path and receiver of a function named by a string, as `named`
/// builds them for a written call.
fn target_name(target: &str) -> (String, String) {
    match target.split_once("::") {
        Some(("awk", name)) => (name.to_string(), "0".to_string()),
        Some((space, name)) => (format!("{space}.{name}"), atom(space)),
        None => (target.to_string(), "0".to_string()),
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        Writer { sink, strings: HashMap::new() }.statement(program);
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms),
            Node::While(test, body) => {
                let before = self.strings.clone();
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
                self.keep_unchanged(&before);
            }
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Assign(target, value, reads) => self.assign(expr.line, target, value, *reads),
            Node::Routine(routine) => self.define(routine, expr),
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                let imports = modules.iter().map(|module| Import {
                    line: expr.line,
                    module: module.path.clone(),
                    name: module.name.clone(),
                    alias: module.alias.clone(),
                    kind: if module.open { IMPORT_STAR } else { IMPORT_MODULE },
                });
                self.sink.facts().imports.extend(imports);
            }
            // As a statement the call is all there is to it.
            Node::Call(callee, args) => {
                let mut atoms = Vec::new();
                if self.store(expr, callee, args).is_none() {
                    self.called(callee, args, &mut atoms);
                }
                self.effect(&merged(atoms), expr.line);
            }
            Node::Case(_) => {}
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

    fn merge(&mut self, expr: &Expr) -> String {
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged(atoms)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => {
                if let Some((first, second)) = self.store(expr, callee, args) {
                    atoms.push(atom(&first));
                    if let Some(second) = second {
                        atoms.push(atom(&second));
                    }
                } else {
                    self.called(callee, args, atoms);
                }
            }
            Node::Instance(callee, args) => self.indirect(callee, args, atoms),
            // A subscript picks an element, so it is not the value read; the
            // calls in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr.line, target, value, *reads);
                let mut names = Vec::new();
                self.targets(target, &mut names, &mut Vec::new(), &mut false);
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            _ => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn branch(&mut self, arms: &[(Option<Expr>, Expr)]) {
        let before = self.strings.clone();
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
        self.keep_unchanged(&before);
    }

    /// A namespace holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        self.sink.contain(of.name.clone().unwrap_or_default(), Vec::new(), expr.line);
        self.expose();
        of.body.iter().for_each(|item| self.statement(item));
        self.sink.close(expr.end);
    }

    /// Other files can use what was just opened.
    fn expose(&mut self) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    /// `function a::b() { ... }` belongs to `a`, wherever it stands.
    fn define(&mut self, routine: &Routine, expr: &Expr) {
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        let name = routine.name.as_deref().unwrap_or_default();
        let (owner, name) = match name.split_once("::") {
            Some(("awk", name)) => (String::new(), name),
            Some((space, name)) => (space.to_string(), name),
            None => (self.sink.owner(), name),
        };
        let outer = std::mem::take(&mut self.strings);
        self.sink.open_in(name.to_string(), owner, names, expr.line);
        self.expose();
        routine.body.iter().for_each(|item| self.statement(item));
        self.sink.close(expr.end);
        self.strings = outer;
    }

    /// Binds what the function that is called stores into, returning the target
    /// names when it stores.
    fn store(&mut self, expr: &Expr, callee: &Expr, args: &[Expr]) -> Option<(String, Option<String>)> {
        let ((first, keeps1), second) = callee.path().and_then(|name| stored(&name, args))?;
        let mut atoms = Vec::new();
        self.called(callee, args, &mut atoms);
        let (line, value) = (expr.line, merged(atoms));
        let second_name = match second {
            Some((second, keeps2)) if keeps1 == keeps2 => {
                self.sink.event(&format!("[\"a\",{line},[{},{}],{value},{}]", quoted(&first), quoted(&second), u8::from(keeps1)));
                Some(second)
            }
            Some((second, keeps2)) => {
                self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", quoted(&first), u8::from(keeps1)));
                self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", quoted(&second), u8::from(keeps2)));
                Some(second)
            }
            None => {
                self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", quoted(&first), u8::from(keeps1)));
                None
            }
        };
        Some((first, second_name))
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver) = match (&callee.node, callee.path()) {
            (Node::Member(base, ..), Some(path)) => (path, self.merge(base)),
            (_, Some(path)) => (path, "0".to_string()),
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        self.push_call(path, receiver, callee.line, args, atoms);
    }

    /// `@callee(args)`: a call to the function whose name a known string holds.
    fn indirect(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let target = match &callee.node {
            Node::Name(name) => self.strings.get(name).cloned(),
            Node::Text(text) => Some(text.clone()),
            _ => None,
        };
        let Some(target) = target.filter(|target| !target.is_empty()) else {
            self.value(callee, atoms);
            args.iter().for_each(|arg| self.value(arg, atoms));
            return;
        };
        let (path, receiver) = target_name(&target);
        self.push_call(path, receiver, callee.line, args, atoms);
    }

    fn push_call(&mut self, path: String, receiver: String, line: u32, args: &[Expr], atoms: &mut Vec<String>) {
        let index = self.sink.call(path, line);
        let values: Vec<String> = args.iter().map(|arg| self.merge(arg)).collect();
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", values.join(",")));
    }

    fn assign(&mut self, line: u32, target: &Expr, value: &Expr, reads: bool) {
        let rendered = self.merge(value);
        let literal = (!reads).then(|| self.literal(value)).flatten();
        self.bind(target, &rendered, line, reads);
        if let Node::Name(name) = &target.node {
            match literal.filter(|text| !text.is_empty()) {
                Some(text) => {
                    self.strings.insert(name.clone(), text);
                }
                None => {
                    self.strings.remove(name);
                }
            }
        } else {
            self.unbind(target);
        }
    }

    /// Forgets bindings a non-scalar target such as a `for (f in a)` head sets.
    fn unbind(&mut self, target: &Expr) {
        match &target.node {
            Node::Name(name) => {
                self.strings.remove(name);
            }
            Node::Merge(items) => items.iter().for_each(|item| self.unbind(item)),
            _ => {}
        }
    }

    /// The string a value is known to hold: a literal or a name bound to one.
    fn literal(&self, expr: &Expr) -> Option<String> {
        match &expr.node {
            Node::Text(text) => Some(text.clone()),
            Node::Name(name) => self.strings.get(name).cloned(),
            _ => None,
        }
    }

    /// Keeps only bindings that no path through a branch or a loop changed.
    fn keep_unchanged(&mut self, before: &HashMap<String, String>) {
        self.strings.retain(|name, value| before.get(name).is_some_and(|old| old == &*value));
    }

    /// `target = value`. It is weak when what was held before is still in it.
    fn bind(&mut self, target: &Expr, value: &str, line: u32, mut weak: bool) {
        let (mut names, mut calls) = (Vec::new(), Vec::new());
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), line);
        if names.is_empty() {
            return self.effect(value, line);
        }
        let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
        self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", names.join(","), u8::from(weak)));
    }

    /// The names an assignment stores into, and the calls made to get there.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(path),
            (Node::Merge(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            (Node::Index(base, inner), _) => {
                inner.iter().for_each(|inner| self.calls_in(inner, calls));
                *weak = true;
                self.targets(base, names, calls, weak);
            }
            _ => self.calls_in(target, calls),
        }
    }
}
