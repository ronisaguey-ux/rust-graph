//! What a D program records: one writer for both readers.

use super::d_tree::{Expr, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use std::collections::BTreeMap;

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The type of each name that is declared with one: none if it is not the
    /// same in all of the file.
    types: BTreeMap<String, Option<String>>,
}

/// What a function without a name hands on, if that is all it does.
fn result(routine: &Routine) -> Option<&Expr> {
    match &routine.body[..] {
        [Expr { node: Node::Return(Some(value)), .. }] => Some(value),
        [Expr { node: Node::Body(items), .. }] => match &items[..] {
            [Expr { node: Node::Return(Some(value)), .. }] => Some(value),
            _ => None,
        },
        _ => None,
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut writer = Writer { sink, types: BTreeMap::new() };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let class = class.rsplit('.').next().unwrap_or_default();
        let known = self.types.entry(name.to_string()).or_insert_with(|| Some(class.to_string()));
        if known.as_deref() != Some(class) {
            *known = None;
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
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Assign(target, value, reads) => self.assign(expr.line, target, value, *reads),
            Node::Routine(routine) if routine.name.is_some() => self.define(routine, expr),
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => {
                for module in modules {
                    let (path, name, alias) = (module.path.clone(), module.name.clone(), module.alias.clone());
                    let named = Import { line: expr.line, module: path, name, alias, kind: IMPORT_MODULE };
                    // Without an alias it hands on what it finds.
                    let alias = if module.shown { String::new() } else { named.alias.clone() };
                    let open = module.open.then(|| Import { alias, kind: IMPORT_STAR, ..named.clone() });
                    self.sink.facts().imports.extend(open.into_iter().chain([named]));
                }
            }
            Node::Declared(of, name) => {
                let mut atoms = Vec::new();
                self.declare(of.as_deref(), name, &mut atoms);
                self.effect(&merged(atoms), expr.line);
            }
            Node::Case(_) => {}
            // A function without arguments is called by its name alone.
            Node::Name(_) | Node::Member(..) | Node::Instance(..) => {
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
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
        self.sink.event(&format!("[\"a\",{line},[{}],{value},{}]", names.join(","), u8::from(weak)));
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
            Node::Name(name) => atoms.push(atom(name)),
            Node::Declared(of, name) => {
                self.declare(of.as_deref(), name, atoms);
                atoms.push(atom(name));
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Instance(..) if expr.applies() => self.called(expr, &[], atoms),
            Node::Member(base, ..) | Node::Instance(base, _) => match expr.path() {
                Some(path) => {
                    self.given(expr, atoms);
                    atoms.push(atom(&path));
                }
                None => {
                    self.value(base, atoms);
                    if let Node::Instance(_, args) = &expr.node {
                        args.iter().for_each(|arg| self.calls_in(arg, atoms));
                    }
                }
            },
            Node::Call(callee, args) => self.called(callee, args, atoms),
            // A subscript picks an element, so it is not the value read; the
            // calls in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(key, value) => {
                self.calls_in(key, atoms);
                self.value(value, atoms);
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr.line, target, value, *reads);
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            // A body of statements is a function of its own; one expression
            // belongs to the function around it.
            Node::Routine(routine) if routine.name.is_none() => match result(routine) {
                Some(result) => self.value(result, atoms),
                None => self.define(routine, expr),
            },
            _ => self.statement(expr),
        }
    }

    /// `of name`: the calls in the arguments of the type run.
    fn declare(&mut self, of: Option<&Expr>, name: &str, atoms: &mut Vec<String>) {
        self.typed(name, of.and_then(Expr::path));
        if let Some(of) = of {
            self.calls_in(of, atoms);
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    /// The calls in the arguments of the templates on a path: `a!(x => b(x)).c`.
    fn given(&mut self, path: &Expr, atoms: &mut Vec<String>) {
        match &path.node {
            Node::Member(base, ..) => self.given(base, atoms),
            Node::Instance(base, args) => {
                self.given(base, atoms);
                args.iter().for_each(|arg| self.calls_in(arg, atoms));
            }
            _ => {}
        }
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
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    /// A type holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let bases = of.bases.iter().filter_map(Expr::path).collect();
        if let Some(name) = &of.name {
            self.sink.contain(name.clone(), bases, expr.line);
            self.expose();
        }
        of.body.iter().for_each(|item| self.statement(item));
        if of.name.is_some() {
            self.sink.close(expr.end);
        }
    }

    /// Other modules can use what was just opened: a name is public in D unless
    /// it says otherwise, and no program uses one that is not.
    fn expose(&mut self) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            symbol.visibility = VIS_PUBLIC;
        }
    }

    fn define(&mut self, routine: &Routine, expr: &Expr) {
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.names(&mut names));
        let name = routine.name.clone().unwrap_or_else(|| format!("<anonymous>@{}", expr.line));
        let owner = if routine.name.is_some() { self.sink.owner() } else { String::new() };
        self.sink.open_in(name, owner, names, expr.line);
        self.expose();
        for param in &routine.params {
            match &param.node {
                Node::Declared(of, name) => self.typed(name, of.as_deref().and_then(Expr::path)),
                Node::Assign(target, value, _) => {
                    if let Node::Declared(of, name) = &target.node {
                        self.typed(name, of.as_deref().and_then(Expr::path));
                    }
                    let value = self.merge(value);
                    let mut names = Vec::new();
                    target.names(&mut names);
                    if value != "0" {
                        self.bind(&names, &value, param.line, true);
                    }
                }
                _ => {}
            }
        }
        routine.body.iter().for_each(|item| self.statement(item));
        self.sink.close(expr.end);
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let path = callee.path();
        if path.is_some() {
            self.given(callee, atoms);
        }
        let mut named = callee;
        while let Node::Instance(base, args) = &named.node {
            if path.is_none() {
                args.iter().for_each(|arg| self.calls_in(arg, atoms));
            }
            named = base;
        }
        let (path, receiver, line) = match (&named.node, path) {
            // `this(a)` in a constructor calls another one.
            (Node::Name(name), _) if name == "self" => ("this".to_string(), "0".to_string(), named.line),
            (Node::Name(name), _) => (name.clone(), "0".to_string(), named.line),
            (Node::Member(base, name, line), path) => (path.unwrap_or_else(|| format!(".{name}")), self.receiver(base), *line),
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let values: Vec<String> = args.iter().map(|arg| self.argument(arg)).collect();
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", values.join(",")));
    }

    /// What stands before the dot. The calls in the arguments of its templates
    /// have been read with the path.
    fn receiver(&mut self, base: &Expr) -> String {
        base.path().map_or_else(|| self.merge(base), |path| atom(&path))
    }

    /// `value`, `name: value`
    fn argument(&mut self, arg: &Expr) -> String {
        match &arg.node {
            Node::Pair(name, value) => match &name.node {
                Node::Name(name) => {
                    let value = self.merge(value);
                    format!("[\"k\",{},{value}]", quoted(name))
                }
                _ => self.merge(arg),
            },
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, line: u32, target: &Expr, value: &Expr, reads: bool) {
        // `a = new A(b)`, `a = A(b)`: only a type has a capital letter.
        let made = match &value.node {
            Node::Call(callee, _) => callee.path().filter(|path| {
                path.rsplit('.').next().is_some_and(|last| last.starts_with(char::is_uppercase))
            }),
            _ => None,
        };
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), line);
        self.bind(&names, &value, line, weak);
        if let Node::Declared(None, name) = &target.node {
            self.typed(name, made);
        }
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(path),
            (Node::Declared(of, name), _) => {
                if of.is_some() {
                    self.declare(of.as_deref(), name, calls);
                }
                names.push(name.clone());
            }
            (Node::Merge(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            (Node::Index(base, inner), _) => {
                inner.iter().for_each(|inner| self.calls_in(inner, calls));
                // `int a[3] = b` declares `a`.
                *weak |= !matches!(base.node, Node::Declared(..));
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
