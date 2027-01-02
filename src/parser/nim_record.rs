//! What a Nim program records: one writer for both readers.
//!
//! Most statements of Nim are also values, so a tree is read in one of two
//! ways: for its events, or for the value it hands on.

use std::collections::HashSet;

use super::fortran::merged;
use super::nim_tree::{Bound, Expr, Module, Node, Routine, Try};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The routines the file gives a body: what only declares one of them is
    /// not another routine.
    defined: HashSet<String>,
    /// What the routine being read is handed. The body handed to a template is
    /// run by its name alone, and so is a procedure, which is a call.
    params: HashSet<String>,
    /// The routine being read stores into `result`.
    results: bool,
    /// Top-level local names exposed by an `export` statement.
    exported: HashSet<String>,
}

/// True for what a statement reads part by part instead of as one value.
fn structured(expr: &Expr) -> bool {
    match &expr.node {
        Node::Types(_) | Node::Import(_) | Node::Export(_) | Node::Return(_) | Node::Body(_) | Node::Branch(_) => true,
        Node::While(..) | Node::Try(_) | Node::Assign(..) | Node::Name(_) | Node::Member(..) => true,
        Node::Routine(routine) => routine.name.is_some(),
        Node::Block(_, _, body) => single(body).is_none(),
        _ => false,
    }
}

/// The one expression a body consists of.
fn single(body: &Expr) -> Option<&Expr> {
    match &body.node {
        Node::Body(items) => items.first().filter(|item| items.len() == 1 && !structured(item)),
        _ => None,
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut defined = HashSet::new();
        program.defines(&mut defined);
        Writer { sink, defined, params: HashSet::new(), results: false, exported: HashSet::new() }.statement(program);
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Branch(arms) => self.branch(arms, None),
            Node::Try(parts) => self.attempt(parts, None),
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Block(call, params, body) if single(body).is_none() => {
                self.statement(call);
                self.block(call, params, body);
            }
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Routine(routine) => match &routine.name {
                Some(name) => self.define(name.clone(), routine, expr),
                None => self.plain(expr),
            },
            Node::Types(lines) => lines.iter().for_each(|line| self.declare(line)),
            Node::Import(modules) => modules.iter().for_each(|module| self.import(module, expr.line)),
            Node::Export(names) => names.iter().for_each(|name| self.export(name, expr.line)),
            // `var a, b: int` only declares.
            Node::Pair(..) | Node::Exported(_) | Node::List(_) if !self.assigns(expr) => {}
            // A procedure without arguments is called by its name alone.
            Node::Name(name) if self.params.contains(name) => self.plain(expr),
            Node::Name(_) | Node::Member(..) => {
                let mut atoms = Vec::new();
                self.called(expr, &[], None, &mut atoms);
                self.effect(&merged(atoms), expr.line);
            }
            _ => self.plain(expr),
        }
    }

    /// True for a list that is more than the names it declares.
    fn assigns(&self, expr: &Expr) -> bool {
        match &expr.node {
            Node::List(items) => items.iter().any(|item| self.assigns(item)),
            Node::Pair(..) | Node::Name(_) | Node::Exported(_) | Node::Constant => false,
            _ => true,
        }
    }

    fn import(&mut self, module: &Module, line: u32) {
        let imports = &mut self.sink.facts().imports;
        let named = Import {
            line,
            module: module.path.clone(),
            name: module.name.clone(),
            alias: module.alias.clone(),
            kind: IMPORT_MODULE,
        };
        match module.kind {
            Bound::Named => imports.push(named),
            Bound::Open => {
                imports.push(Import { kind: IMPORT_STAR, ..named.clone() });
                imports.push(named);
            }
            Bound::Included => imports.push(Import { alias: String::new(), kind: IMPORT_STAR, ..named }),
        }
    }

    /// `export a` hands on what the module `a` offers, `export a.b` one name of
    /// it, and `export x` a name imported with `from` or defined in this module.
    /// An import without an alias is one that goes on to who imports this.
    fn export(&mut self, name: &Expr, line: u32) {
        let Some(path) = name.path() else { return };
        let imports = &mut self.sink.facts().imports;
        let of = |alias: &str| imports.iter().find(|import| import.alias == alias && import.name.is_empty());
        let handed = match (of(&path), path.split_once('.')) {
            (Some(module), _) => Import { line, module: module.module.clone(), kind: IMPORT_STAR, ..Import::default() },
            (None, Some((module, name))) => match of(module) {
                Some(module) => Import { line, module: module.module.clone(), name: name.to_string(), alias: name.to_string(), kind: IMPORT_MODULE },
                None => return,
            },
            (None, None) => match imports.iter().find(|import| import.alias == path && !import.name.is_empty()) {
                Some(named) => Import {
                    line,
                    module: named.module.clone(),
                    name: named.name.clone(),
                    alias: named.alias.clone(),
                    kind: IMPORT_MODULE,
                },
                None => {
                    for symbol in &mut self.sink.facts().symbols {
                        if symbol.owner.is_empty() && symbol.name == path {
                            symbol.visibility = VIS_PUBLIC;
                        }
                    }
                    self.exported.insert(path);
                    return;
                }
            },
        };
        imports.push(handed);
    }

    /// Whether other modules can use what was just opened.
    fn expose(&mut self, exported: bool) {
        if let Some(symbol) = self.sink.facts().symbols.last_mut() {
            if exported || (symbol.owner.is_empty() && self.exported.contains(&symbol.name)) {
                symbol.visibility = VIS_PUBLIC;
            }
        }
    }

    /// `Name[T] = ref object of Base`
    fn declare(&mut self, line: &Expr) {
        let Node::Assign(target, of, _) = &line.node else { return };
        let target = if let Node::Index(base, _) = &target.node { base } else { target };
        let (target, exported) = if let Node::Exported(name) = &target.node { (name, true) } else { (target, false) };
        if let Some(name) = target.path() {
            let base = match &of.node {
                Node::Object(Some(base)) => match &base.node {
                    Node::Index(base, _) => base.path(),
                    _ => base.path(),
                },
                _ => None,
            };
            self.sink.contain_in(name, String::new(), base.into_iter().collect(), line.line);
            self.expose(exported);
            self.sink.close(line.end);
        }
    }

    /// A body that is handed to a call. What it is handed itself comes from what
    /// is before the dot.
    fn block(&mut self, call: &Expr, params: &[Expr], body: &Expr) {
        self.sink.event("[\"b\"]");
        self.given(call, params);
        self.statement(body);
        self.sink.event("[\"j\"]");
    }

    fn given(&mut self, call: &Expr, params: &[Expr]) {
        let mut names = Vec::new();
        params.iter().for_each(|param| param.declared(&mut names));
        let from = match &call.node {
            Node::Call(callee, _) => match &callee.node {
                Node::Member(base, ..) => base.path(),
                _ => None,
            },
            _ => None,
        };
        if let (Some(from), Some(first)) = (from, params.first()) {
            self.bind(&names, &atom(&from), first.line, false);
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
        self.results |= names.iter().any(|name| name == "result" || name.starts_with("result."));
        if names.len() == 1 {
            let one = quoted(&names[0]);
            self.sink.event(&format!("[\"a\",{line},[{one}],{value},{}]", u8::from(weak)));
            return;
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
            Node::Constant | Node::Text(_) | Node::Object(_) => {}
            Node::Name(name) if matches!(name.as_str(), "_" | "true" | "false") => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Merge(items) | Node::List(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Table(items) => {
                for item in items {
                    if let Node::Pair(key, _) = &item.node {
                        self.value(key, atoms);
                    }
                    self.value(item, atoms);
                }
            }
            Node::Slash(left, right) => {
                self.value(left, atoms);
                self.value(right, atoms);
            }
            Node::Body(items) => {
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
            }
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, None, atoms),
            Node::Block(call, params, body) => match (single(body), &call.node) {
                (Some(result), Node::Call(callee, args)) => {
                    self.given(call, params);
                    self.called(callee, args, Some(result), atoms);
                }
                _ => {
                    self.value(call, atoms);
                    self.block(call, params, body);
                }
            },
            // A subscript picks an element, so it is not the value read; the
            // calls in it still run.
            Node::Index(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Pair(_, value) | Node::Alias(value, _) | Node::Exported(value) => self.value(value, atoms),
            Node::Assign(target, value, reads) => {
                self.assign(expr, target, value, *reads);
                let mut names = Vec::new();
                target.declared(&mut names);
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            // A body of statements is a function of its own; one expression
            // belongs to the routine around it.
            Node::Routine(routine) if routine.name.is_none() => match &routine.body {
                None => {}
                Some(body) => match single(body).or(Some(body).filter(|body| !structured(body))) {
                    Some(result) => self.value(result, atoms),
                    None => self.define(format!("<anonymous>@{}", expr.line), routine, expr),
                },
            },
            Node::Branch(arms) => self.branch(arms, Some(atoms)),
            Node::Try(parts) => self.attempt(parts, Some(atoms)),
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Routine(_) | Node::Types(_) | Node::While(..) | Node::Import(_) | Node::Export(_) => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    /// The values of the arms go to `atoms`, or are events of their arm.
    fn branch(&mut self, arms: &[(Option<Expr>, Expr)], mut atoms: Option<&mut Vec<String>>) {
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
            self.arm(arm, atoms.as_deref_mut());
        }
        if !arms.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn attempt(&mut self, parts: &Try, mut atoms: Option<&mut Vec<String>>) {
        self.sink.event("[\"b\"]");
        self.arm(&parts.body, atoms.as_deref_mut());
        for (name, handler) in &parts.handlers {
            self.sink.event("[\"e\"]");
            if let Some(name) = name {
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            self.arm(handler, atoms.as_deref_mut());
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    fn arm(&mut self, arm: &Expr, atoms: Option<&mut Vec<String>>) {
        match atoms {
            Some(atoms) => self.value(arm, atoms),
            None => self.statement(arm),
        }
    }

    fn define(&mut self, name: String, routine: &Routine, expr: &Expr) {
        if routine.body.is_none() && self.defined.contains(&name) {
            return;
        }
        let mut names = Vec::new();
        routine.params.iter().for_each(|param| param.declared(&mut names));
        // A routine in another one sees what that one is handed.
        let params = if names.is_empty() && self.params.is_empty() {
            HashSet::new()
        } else {
            let within = self.params.iter().chain(&names).cloned().collect();
            std::mem::replace(&mut self.params, within)
        };
        let results = std::mem::replace(&mut self.results, false);
        self.sink.open_in(name, String::new(), names, expr.line);
        self.expose(routine.exported);
        for param in &routine.params {
            if let Node::Assign(param, value, _) = &param.node {
                let value = self.merge(value);
                let mut names = Vec::new();
                param.declared(&mut names);
                if value != "0" {
                    self.bind(&names, &value, param.line, true);
                }
            }
        }
        match &routine.body {
            Some(body) if routine.returns => self.result(body),
            Some(body) => self.statement(body),
            None => {}
        }
        self.sink.close(expr.end);
        (self.params, self.results) = (params, results);
    }

    /// A routine hands on its last value, or what it has stored into `result`.
    fn result(&mut self, body: &Expr) {
        let mut atoms = Vec::new();
        self.value(body, &mut atoms);
        let last = match &body.node {
            Node::Body(items) => items.last().unwrap_or(body),
            _ => body,
        };
        if self.results && !matches!(last.node, Node::Return(_)) {
            atoms.push(atom("result"));
        }
        let value = merged(atoms);
        if value != "0" {
            self.sink.event(&format!("[\"r\",{},{value}]", last.line));
        }
    }

    /// `callee(args)`, with what its block results in as the last argument.
    fn called(&mut self, callee: &Expr, args: &[Expr], result: Option<&Expr>, atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => (callee.path().unwrap_or_else(|| format!(".{name}")), self.merge(base), *line),
            // `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().chain(result).for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let mut values: Vec<String> = args.iter().map(|arg| self.argument(arg)).collect();
        values.extend(result.map(|result| self.merge(result)));
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", values.join(",")));
    }

    /// `value`, `name = value`, `name: value`
    fn argument(&mut self, arg: &Expr) -> String {
        match &arg.node {
            Node::Pair(name, value) | Node::Assign(name, value, false) => match &name.node {
                Node::Name(name) => {
                    let value = self.merge(value);
                    format!("[\"k\",{},{value}]", quoted(name))
                }
                _ => self.merge(value),
            },
            _ => self.merge(arg),
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.extend((path != "_").then_some(path)),
            (Node::List(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            (Node::Pair(inner, _) | Node::Exported(inner), _) => self.targets(inner, names, calls, weak),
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
