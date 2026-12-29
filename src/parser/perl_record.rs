//! What a Perl program records: one writer for both readers.
//!
//! A block that is given to a function, `map { ... } @a`, runs where it stands
//! on the values that follow it, and a `sub { ... }` that is an argument runs
//! there too. Only one that is stored under a name is a function. What a
//! function does last is what it results in.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::fortran::merged;
use super::perl_tree::{is_first, uses, GIVEN, TOPIC};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR};
use std::collections::{BTreeMap, HashSet};

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    /// The class of each name that holds what a constructor made: none if it is
    /// not the same in all of the file.
    types: BTreeMap<String, Option<String>>,
    /// The functions that are declared or imported here by name.
    known: HashSet<String>,
    /// The package around what is read.
    package: String,
    /// How many functions are around what is read.
    within: u32,
    /// What is read is in a method that names nothing it is given.
    unnamed: bool,
    /// What the block being read ends in. None in a function.
    ends: Option<Vec<String>>,
    /// What the `return`s of the closure being read have handed on. None in a
    /// function.
    handed: Option<Vec<String>>,
}

/// True for a block of one value, which needs no block of its own.
fn is_value(body: &[Expr]) -> bool {
    match body {
        [] => true,
        [only] => matches!(
            only.node,
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..)
        ),
        _ => false,
    }
}

/// Every function that is declared or imported by name.
fn functions(expr: &Expr, found: &mut HashSet<String>) {
    match &expr.node {
        Node::Routine(routine) => found.extend(routine.name.iter().cloned()),
        Node::Import(modules) => found.extend(modules.iter().filter(|module| !module.name.is_empty()).map(|module| module.name.clone())),
        _ => {}
    }
    expr.node.each(&mut |inner| functions(inner, found));
}

/// The function that `my $f = sub { ... }` and `*f = sub { ... }` declare.
fn defined<'e>(target: &Expr, value: &'e Expr) -> Option<(String, &'e Routine)> {
    match (&target.node, &value.node) {
        (Node::Declared(_, name), Node::Routine(routine)) if routine.name.is_none() => Some((name.clone(), routine)),
        _ => None,
    }
}

/// The class of what `A::B->new(c)` makes.
fn made(value: &Expr) -> Option<String> {
    let Node::Call(callee, _) = &value.node else { return None };
    let Node::Member(class, method, _) = &callee.node else { return None };
    class.path().filter(|class| method == "new" && class.starts_with(char::is_uppercase))
}

/// `$class->a` and `__PACKAGE__->a` are what `$self->a` is.
fn own(path: String) -> String {
    match path.split_once('.') {
        Some(("class" | "this" | "proto", rest)) => format!("self.{rest}"),
        _ => path,
    }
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

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &Expr) {
        let mut known = HashSet::new();
        functions(program, &mut known);
        let mut writer = Writer { sink, types: BTreeMap::new(), known, package: String::new(), within: 0, unnamed: false, ends: None, handed: None };
        writer.statement(program);
        let known = writer.types.into_iter().filter_map(|(name, class)| Some((name, class?)));
        writer.sink.facts().vars.extend(known);
    }

    fn typed(&mut self, name: &str, class: Option<String>) {
        let Some(class) = class else { return };
        let known = self.types.entry(name.to_string()).or_insert_with(|| Some(class.clone()));
        if known.as_ref() != Some(&class) {
            *known = None;
        }
    }

    /// `@_` is what the function around it is given, or the program.
    fn named(&self, path: &str) -> String {
        match path {
            GIVEN if self.within == 0 => "ARGV".to_string(),
            GIVEN => "_".to_string(),
            _ => path.to_string(),
        }
    }

    fn atom(&self, path: &str) -> String {
        atom(&self.named(path))
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            // `open(...) or return`
            Node::Merge(items) if items.iter().any(|item| matches!(item.node, Node::Branch(_))) => {
                items.iter().for_each(|item| self.statement(item));
            }
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.statement(arm)),
            Node::Try(parts) => self.attempt(parts, |writer, body| writer.statement(body)),
            Node::While(test, body) => {
                self.statement(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Return(value) => self.hand_on(value.as_deref(), expr.line),
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Routine(routine) if routine.name.is_some() => {
                self.define(routine.name.clone().unwrap_or_default(), routine, expr);
            }
            Node::Type(of) => self.contain(of, expr),
            Node::Import(modules) => modules.iter().for_each(|module| self.import(module, expr.line)),
            Node::Call(callee, args) if self.is_has(callee) => self.attributes(args, expr),
            Node::Declared(..) => {}
            _ => {
                let value = self.merge(expr);
                self.effect(&value, expr.line);
            }
        }
    }

    fn import(&mut self, Module { path, alias, name, open, .. }: &Module, line: u32) {
        let one = Import { line, module: path.clone(), alias: alias.clone(), name: name.clone(), kind: IMPORT_MODULE };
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
            Node::Body(items) => {
                if let Some((last, items)) = items.split_last() {
                    items.iter().for_each(|item| self.statement(item));
                    self.last(last);
                }
            }
            Node::Branch(arms) => self.branch(arms, |writer, arm| writer.last(arm)),
            Node::Merge(items) if items.iter().any(|item| matches!(item.node, Node::Branch(_))) => self.statement(expr),
            Node::Name(_) | Node::Merge(_) | Node::Member(..) | Node::Call(..) | Node::Index(..) | Node::Pair(..) | Node::Instance(..) | Node::Try(_) => {
                self.result(expr);
            }
            Node::Routine(routine) if routine.name.is_none() => self.result(expr),
            _ => self.statement(expr),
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
        let names: Vec<String> = names.iter().map(|name| quoted(&self.named(name))).collect();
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
            Node::Constant | Node::Text(_) | Node::Case(_) => {}
            Node::Name(name) | Node::Declared(_, name) => atoms.push(self.atom(name)),
            // `DEBUG`: a word of which nothing is known says itself.
            Node::Instance(name, _) => {
                if name.path().is_some_and(|name| self.known.contains(name.rsplit('.').next().unwrap_or_default())) {
                    self.called(name, &[], atoms);
                }
            }
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(self.atom(&path)),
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
                atoms.extend(names.iter().map(|name| self.atom(name)));
            }
            Node::Routine(routine) if routine.name.is_none() => self.closure(routine, &[], "0", expr.line, atoms),
            // `return` in an `eval` ends the `eval`.
            Node::Try(parts) => {
                let around = self.handed.replace(Vec::new());
                let ends = self.ends.replace(Vec::new());
                self.attempt(parts, |writer, body| writer.last(body));
                atoms.extend(std::mem::replace(&mut self.handed, around).unwrap_or_default());
                atoms.extend(std::mem::replace(&mut self.ends, ends).unwrap_or_default());
            }
            Node::Body(_) | Node::Branch(_) => {
                let around = self.ends.replace(Vec::new());
                self.last(expr);
                atoms.extend(std::mem::replace(&mut self.ends, around).unwrap_or_default());
            }
            Node::Routine(_) | Node::Type(_) | Node::While(..) | Node::Return(_) | Node::Import(_) => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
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

    /// A package holds its functions; what else runs in it belongs around it.
    fn contain(&mut self, of: &Type, expr: &Expr) {
        let bases = of.bases.iter().filter_map(Expr::path).collect();
        let name = of.name.clone().unwrap_or_default();
        self.sink.contain(name.clone(), bases, expr.line);
        let around = std::mem::replace(&mut self.package, name);
        of.body.iter().for_each(|item| self.statement(item));
        self.package = around;
        self.sink.close(expr.end);
    }

    /// `sub A::b` is a function of `A`, wherever it stands.
    fn define(&mut self, name: String, routine: &Routine, expr: &Expr) {
        let (owner, name) = match name.rsplit_once('.') {
            Some((owner, name)) => (owner.to_string(), name.to_string()),
            None => (self.package.clone(), name),
        };
        let (handed, ends) = (self.handed.take(), self.ends.take());
        let unnamed = self.unnamed;
        self.unnamed = self.names_nothing(routine);
        self.within += 1;
        let params = params_of(routine).iter().map(|name| self.named(name)).collect();
        self.sink.open_in(name, owner, params, expr.line);
        self.run(routine);
        self.sink.close(expr.end);
        self.within -= 1;
        (self.handed, self.ends, self.unnamed) = (handed, ends, unnamed);
    }

    /// True for a function of a package that gives no name to what it gets.
    fn names_nothing(&self, routine: &Routine) -> bool {
        !self.package.is_empty() && params_of(routine).iter().all(|name| name == GIVEN)
    }

    /// The defaults of the parameters, and the body.
    fn run(&mut self, routine: &Routine) {
        for param in &routine.params {
            if let Node::Assign(target, value, _) = &param.node {
                let value = self.merge(value);
                let mut names = Vec::new();
                target.names(&mut names);
                if value != "0" {
                    self.bind(&names, &value, param.line, true);
                }
            }
        }
        if let Some((last, items)) = routine.body.split_last() {
            items.iter().for_each(|item| self.statement(item));
            self.last(last);
        }
    }

    /// A block or a closure, where it is written. `from` is what `names` hold
    /// in it.
    fn closure(&mut self, routine: &Routine, names: &[String], from: &str, line: u32, atoms: &mut Vec<String>) {
        let alone = is_value(&routine.body);
        if !alone {
            self.sink.event("[\"b\"]");
        }
        if !names.is_empty() {
            self.bind(names, from, line, false);
        }
        // `return` in a block ends the function around it.
        let own = !routine.silent;
        self.within += u32::from(own);
        let unnamed = self.unnamed;
        // `has a => sub { shift->b }`: what a package hands out is a method.
        if own {
            self.unnamed = self.within == 1 && self.names_nothing(routine);
        }
        let handed = own.then(|| self.handed.replace(Vec::new()));
        let ends = self.ends.replace(Vec::new());
        self.run(routine);
        if let Some(handed) = handed {
            atoms.extend(std::mem::replace(&mut self.handed, handed).unwrap_or_default());
        }
        atoms.extend(std::mem::replace(&mut self.ends, ends).unwrap_or_default());
        self.within -= u32::from(own);
        self.unnamed = unnamed;
        if !alone {
            self.sink.event("[\"j\"]");
        }
    }

    /// `callee(args)`
    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, name, line) => {
                let receiver = self.merge(base);
                // `$a->A::b(c)` says whose `b` it is.
                let path = if name.contains('.') { Some(name.clone()) } else { callee.path().map(own) };
                // `shift->a` in a method that names nothing it is given.
                let sender = if self.unnamed && is_first(base) { "self" } else { "" };
                (path.unwrap_or_else(|| format!("{sender}.{name}")), receiver, *line)
            }
            // `f(x)->(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        // `SUPER::new` is of the class around it.
        let receiver = if path.starts_with("SUPER.") && receiver == "0" { atom("self") } else { receiver };
        let index = self.sink.call(path, line);
        let values = self.arguments(args, origin(callee));
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", values.join(",")));
    }

    /// What a function is given. `a => 1` and all that follows it go together:
    /// the function reads them by their names.
    fn arguments(&mut self, args: &[Expr], origin: Option<String>) -> Vec<String> {
        if let Some((Expr { node: Node::Routine(block), line, .. }, rest)) = args.split_first().filter(|(first, _)| is_block(first)) {
            return self.worked(block, rest, *line);
        }
        let from = origin.map_or_else(|| "0".to_string(), |origin| self.atom(&origin));
        let named = args.iter().position(|arg| matches!(arg.node, Node::Pair(..))).unwrap_or(args.len());
        let mut values: Vec<String> = args[..named].iter().map(|arg| self.argument(arg, &from)).collect();
        if named < args.len() {
            values.push(merged(args[named..].iter().map(|arg| self.argument(arg, &from)).filter(|value| value != "0").collect()));
        }
        values
    }

    fn argument(&mut self, arg: &Expr, from: &str) -> String {
        let routine = match &arg.node {
            Node::Routine(routine) => routine,
            Node::Pair(_, value) => match &value.node {
                Node::Routine(routine) => routine,
                _ => return self.merge(arg),
            },
            _ => return self.merge(arg),
        };
        let mut atoms = Vec::new();
        self.closure(routine, &params_of(routine), from, arg.line, &mut atoms);
        merged(atoms)
    }

    /// `map { ... } rest`: the block works on each of the values.
    fn worked(&mut self, block: &Routine, rest: &[Expr], line: u32) -> Vec<String> {
        let reads = |name: &str| block.body.iter().any(|item| uses(item, name));
        let mut names: Vec<String> = Vec::new();
        if reads(TOPIC) {
            names.push(TOPIC.to_string());
        }
        // `sort { $a <=> $b } @c`
        if reads("a") && reads("b") {
            names.extend(["a".to_string(), "b".to_string()]);
        }
        let mut values: Vec<String> = rest.iter().map(|arg| self.merge(arg)).collect();
        let mut from = merged(values.iter().filter(|value| *value != "0").cloned().collect());
        // A call is written once, so what it results in goes by a name.
        if let Some(name) = names.first().filter(|_| from.contains("[\"c\"")) {
            let name = name.clone();
            self.bind(std::slice::from_ref(&name), &from, line, false);
            from = atom(&name);
            values = vec![from.clone()];
            names.remove(0);
        }
        let mut atoms = Vec::new();
        self.closure(block, &names, &from, line, &mut atoms);
        values.insert(0, merged(atoms));
        values
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        if let Some((name, routine)) = defined(target, value) {
            return self.define(name, routine, expr);
        }
        let made = made(value);
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        if let [name] = names.as_slice() {
            self.typed(name, made.filter(|_| !weak));
        }
        self.bind(&names, &value, expr.line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.push(path),
            (Node::Declared(_, name), _) => names.push(name.clone()),
            (Node::Merge(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            // `(my $a = $b) =~ s/c//`
            (Node::Assign(inner, value, reads), _) => {
                self.assign(target, inner, value, *reads);
                self.targets(inner, names, calls, weak);
            }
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

impl<'s, S: Sink> Writer<'s, S> {
    /// True for a `has` attribute declaration in a package that does not define
    /// or import its own `has`.
    fn is_has(&self, callee: &Expr) -> bool {
        !self.package.is_empty() && !self.known.contains("has") && matches!(&callee.node, Node::Name(name) if name == "has")
    }

    /// `has 'a'`, `has [qw(a b)]`, `has a => 1`, `has a => sub { ... }`, and
    /// Moose/Moo option lists `has a => (is => 'ro', default => sub { ... })`:
    /// each declared attribute is a method on the enclosing package.
    fn attributes(&mut self, args: &[Expr], expr: &Expr) {
        let Some((first, rest)) = args.split_first() else {
            let value = self.merge(expr);
            return self.effect(&value, expr.line);
        };
        let mut names = Vec::new();
        let (builder, value) = match &first.node {
            Node::Pair(target, val) => {
                attr_names(target, &mut names);
                match &val.node {
                    Node::Routine(routine) if routine.name.is_none() => (Some(routine.as_ref()), None),
                    Node::Merge(items) => (default_routine(items), Some(val.as_ref())),
                    _ => (None, Some(val.as_ref())),
                }
            }
            Node::Text(_) | Node::Merge(_) => {
                attr_names(first, &mut names);
                (None, None)
            }
            _ => (None, None),
        };
        if names.is_empty() {
            let value = self.merge(expr);
            return self.effect(&value, expr.line);
        }
        let empty = Routine::default();
        for (i, name) in names.into_iter().enumerate() {
            let routine = if i == 0 { builder.unwrap_or(&empty) } else { &empty };
            self.define(name, routine, expr);
        }
        if let Some(val) = value {
            if let (Some(_), Node::Merge(items)) = (builder, &val.node) {
                let mut skipped = false;
                for item in items {
                    if !skipped && is_default_pair(item) {
                        skipped = true;
                        continue;
                    }
                    let merged = self.merge(item);
                    self.effect(&merged, item.line);
                }
            } else {
                let merged = self.merge(val);
                self.effect(&merged, val.line);
            }
        }
        for arg in rest {
            let merged = self.merge(arg);
            self.effect(&merged, arg.line);
        }
    }
}

/// Attribute names in a `has` target: `'a'`, `a`, or `[qw(a b)]`.
fn attr_names(expr: &Expr, names: &mut Vec<String>) {
    match &expr.node {
        Node::Text(name)
            if !name.is_empty()
                && name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') =>
        {
            names.push(name.clone());
        }
        Node::Merge(items) => items.iter().for_each(|item| attr_names(item, names)),
        _ => {}
    }
}

fn is_default_pair(item: &Expr) -> bool {
    matches!(
        &item.node,
        Node::Pair(k, v)
            if matches!(&k.node, Node::Text(name) if name == "default" || name == "builder")
                && matches!(&v.node, Node::Routine(r) if r.name.is_none())
    )
}

fn default_routine(items: &[Expr]) -> Option<&Routine> {
    items.iter().find_map(|item| match &item.node {
        Node::Pair(k, v) if matches!(&k.node, Node::Text(name) if name == "default" || name == "builder") => match &v.node {
            Node::Routine(r) if r.name.is_none() => Some(r.as_ref()),
            _ => None,
        },
        _ => None,
    })
}

fn is_block(expr: &Expr) -> bool {
    matches!(&expr.node, Node::Routine(routine) if routine.silent)
}

fn params_of(routine: &Routine) -> Vec<String> {
    let mut names = Vec::new();
    routine.params.iter().for_each(|param| param.names(&mut names));
    names
}
