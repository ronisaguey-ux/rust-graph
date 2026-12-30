//! What an Erlang module records: one writer for both readers.
//!
//! A function is one symbol for each arity, with an arm for each clause. What a
//! pattern stores into comes from what is matched against it.

use std::collections::HashSet;

use super::erlang_tree::{Clause, Expr, Node, Try};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};

/// The macros the compiler defines, which are constants.
const PREDEFINED: &[&str] = &[
    "MODULE", "MODULE_STRING", "FILE", "LINE", "MACHINE", "FUNCTION_NAME", "FUNCTION_ARITY", "OTP_RELEASE", "FEATURE_AVAILABLE",
    "FEATURE_ENABLED",
];

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    module: Option<String>,
    /// The modules already recorded as used by this one.
    used: HashSet<String>,
    exports: HashSet<(String, usize)>,
    /// `-compile(export_all)`
    open: bool,
}

/// The one expression a body consists of, unless it is read part by part.
fn single(body: &Expr) -> Option<&Expr> {
    match &body.node {
        Node::Body(items) => {
            let only = items.first().filter(|_| items.len() == 1)?;
            (!matches!(only.node, Node::Match(..) | Node::Case(..) | Node::Try(_) | Node::Body(_))).then_some(only)
        }
        _ => None,
    }
}

/// `-export([f/1])`
fn exported(item: &Expr) -> Option<(String, usize)> {
    match &item.node {
        Node::Merge(sides) => match (&sides[0].node, &sides.get(1)?.node) {
            (Node::Atom(name) | Node::Macro(name), Node::Number(arity)) => Some((name.clone(), *arity)),
            _ => None,
        },
        _ => None,
    }
}

fn items(expr: &Expr) -> &[Expr] {
    match &expr.node {
        Node::List(items) => items,
        _ => std::slice::from_ref(expr),
    }
}

/// The variable that is a whole parameter: `X`, `#r{} = X`.
fn whole(arg: &Expr) -> Option<&String> {
    match &arg.node {
        Node::Variable(name) if name != "_" => Some(name),
        Node::Match(left, right) => whole(left).or_else(|| whole(right)),
        _ => None,
    }
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, forms: &[Expr]) {
        let mut writer = Writer {
            sink,
            module: None,
            used: HashSet::new(),
            exports: HashSet::new(),
            open: false,
        };
        forms.iter().for_each(|form| writer.statement(form));
        // Who includes a header has all that is in it.
        let open = writer.open || writer.module.is_none();
        let exports = writer.exports;
        for symbol in &mut writer.sink.facts().symbols {
            if open || exports.contains(&(symbol.name.clone(), symbol.params.len())) {
                symbol.visibility = VIS_PUBLIC;
            }
        }
    }

    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Attribute(name, items) => self.attribute(name, items, expr.line),
            Node::Function(clauses) => self.function(clauses, expr),
            Node::Body(items) => items.iter().for_each(|item| self.statement(item)),
            Node::Match(target, value) => {
                let value = self.merge(value);
                self.store(target, &value, expr.line);
            }
            Node::Case(of, clauses) => self.choose(of, clauses, expr.line, None),
            Node::Try(parts) => self.attempt(parts, None),
            _ => self.plain(expr),
        }
    }

    fn attribute(&mut self, name: &str, args: &[Expr], line: u32) {
        let first = args.first().and_then(Expr::name);
        match name {
            "module" => self.module = first.map(str::to_string),
            "export" => self.exports.extend(args.iter().flat_map(items).filter_map(exported)),
            "compile" => {
                self.open |= args.iter().flat_map(items).any(|option| option.name() == Some("export_all"));
            }
            "behaviour" | "behavior" => first.into_iter().for_each(|module| self.uses(module, line)),
            "include" | "include_lib" => {
                if let Some(Expr { node: Node::Text(path), .. }) = args.first() {
                    let import = Import { line, module: path.clone(), kind: IMPORT_STAR, ..Import::default() };
                    self.sink.facts().imports.push(import);
                }
            }
            "import" => {
                let Some(module) = first else { return };
                let names = args[1..].iter().flat_map(items).filter_map(exported);
                let imports = names.map(|(name, _)| Import {
                    line,
                    module: module.to_string(),
                    alias: name.clone(),
                    name,
                    kind: IMPORT_MODULE,
                });
                self.sink.facts().imports.extend(imports);
            }
            "define" => args.iter().skip(1).for_each(|value| self.plain(value)),
            "record" => {
                for field in args.iter().flat_map(items) {
                    if let Node::Match(_, value) = &field.node {
                        self.plain(value);
                    }
                }
            }
            _ => {}
        }
    }

    /// A call to `module:f` finds the module by its name, without an import.
    fn uses(&mut self, module: &str, line: u32) {
        if self.used.insert(module.to_string()) {
            let import = Import { line, module: module.to_string(), alias: module.to_string(), kind: IMPORT_MODULE, ..Import::default() };
            self.sink.facts().imports.push(import);
        }
    }

    fn function(&mut self, clauses: &[Clause], expr: &Expr) {
        let named = clauses.iter().find_map(|clause| clause.body.as_ref().and_then(|_| clause.name()));
        match named {
            Some(name) => self.define(name.to_string(), clauses, expr),
            None => clauses.iter().flat_map(|clause| clause.head.iter().chain(&clause.body)).for_each(|part| self.statement(part)),
        }
    }

    fn define(&mut self, name: String, clauses: &[Clause], expr: &Expr) {
        let arity = clauses.iter().map(|clause| clause.args().len()).max().unwrap_or(0);
        let named = |at: usize| clauses.iter().find_map(|clause| whole(clause.args().get(at)?)).cloned();
        let params: Vec<String> = (0..arity).map(|at| named(at).unwrap_or_else(|| "_".to_string())).collect();
        self.sink.open_in(name, String::new(), params.clone(), expr.line);
        for (at, clause) in clauses.iter().enumerate() {
            self.fork(at, clauses.len() > 1);
            for (param, arg) in params.iter().zip(clause.args()) {
                let mut names = Vec::new();
                arg.declared(&mut names);
                names.retain(|name| name != param);
                if !names.is_empty() {
                    let value = if param == "_" { "0".to_string() } else { atom(param) };
                    self.bind(&names, &value, arg.line);
                }
            }
            clause.tests.iter().for_each(|test| self.plain(test));
            if let Some(body) = &clause.body {
                self.result(body);
            }
        }
        if clauses.len() > 1 {
            self.sink.event("[\"j\"]");
        }
        self.sink.close(expr.end);
    }

    fn fork(&mut self, at: usize, forks: bool) {
        if forks {
            self.sink.event(if at == 0 { "[\"b\"]" } else { "[\"e\"]" });
        }
    }

    /// A clause hands on its last value.
    fn result(&mut self, body: &Expr) {
        let value = self.merge(body);
        let last = match &body.node {
            Node::Body(items) => items.last().map_or(body.line, |last| last.line),
            _ => body.line,
        };
        if value != "0" {
            self.sink.event(&format!("[\"r\",{last},{value}]"));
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

    fn bind(&mut self, names: &[String], value: &str, line: u32) {
        let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
        self.sink.event(&format!("[\"a\",{line},[{}],{value},0]", names.join(",")));
    }

    /// `pattern = value`. One without a variable only compares.
    fn store(&mut self, pattern: &Expr, value: &str, line: u32) {
        let mut names = Vec::new();
        pattern.declared(&mut names);
        match names.is_empty() {
            true => self.effect(value, line),
            false => self.bind(&names, value, line),
        }
    }

    /// The clauses of a `case`, an `if` or a `receive`. Their values go to
    /// `atoms`, or are events of their arm.
    fn choose(&mut self, of: &Expr, clauses: &[Clause], line: u32, atoms: Option<&mut Vec<String>>) {
        let value = self.merge(of);
        self.arms(&value, clauses, line, atoms);
    }

    fn arms(&mut self, value: &str, clauses: &[Clause], line: u32, mut atoms: Option<&mut Vec<String>>) {
        let mut names = Vec::new();
        clauses.iter().filter_map(|clause| clause.head.as_ref()).for_each(|head| head.declared(&mut names));
        if names.is_empty() {
            self.effect(value, line);
        }
        for (at, clause) in clauses.iter().enumerate() {
            self.fork(at, true);
            self.arm(clause, value, atoms.as_deref_mut());
        }
        if !clauses.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn arm(&mut self, clause: &Clause, value: &str, atoms: Option<&mut Vec<String>>) {
        if let Some(head) = &clause.head {
            let mut names = Vec::new();
            head.declared(&mut names);
            if !names.is_empty() {
                self.bind(&names, value, head.line);
            }
        }
        clause.tests.iter().for_each(|test| self.plain(test));
        if let Some(body) = &clause.body {
            self.read(body, atoms);
        }
    }

    fn read(&mut self, body: &Expr, atoms: Option<&mut Vec<String>>) {
        match atoms {
            Some(atoms) => self.value(body, atoms),
            None => self.statement(body),
        }
    }

    fn attempt(&mut self, parts: &Try, mut atoms: Option<&mut Vec<String>>) {
        self.sink.event("[\"b\"]");
        if parts.arms.is_empty() {
            self.read(&parts.body, atoms.as_deref_mut());
        } else {
            self.choose(&parts.body, &parts.arms, parts.body.line, atoms.as_deref_mut());
        }
        for handler in &parts.handlers {
            self.sink.event("[\"e\"]");
            self.arm(handler, "0", atoms.as_deref_mut());
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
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
            Node::Constant | Node::Number(_) | Node::Text(_) | Node::Atom(_) => {}
            Node::Variable(name) if name == "_" => {}
            Node::Macro(name) if PREDEFINED.contains(&name.as_str()) => {}
            Node::Variable(name) | Node::Macro(name) => atoms.push(atom(name)),
            Node::Merge(items) | Node::List(items) | Node::Group(items) | Node::Binary(items) => {
                items.iter().for_each(|item| self.value(item, atoms));
            }
            Node::Comprehension(results, parts) => {
                parts.iter().for_each(|part| self.part(part));
                results.iter().for_each(|result| self.value(result, atoms));
            }
            Node::Record(base, items) => {
                base.iter().for_each(|base| self.value(base, atoms));
                items.iter().for_each(|item| self.value(item, atoms));
            }
            Node::Field(base, field) => match &base.bare().node {
                Node::Variable(name) => atoms.push(atom(&format!("{name}.{field}"))),
                _ => self.value(base, atoms),
            },
            Node::Remote(left, right) | Node::Pair(left, right) | Node::Generator(left, right) => {
                self.value(left, atoms);
                self.value(right, atoms);
            }
            Node::Call(callee, args) => self.called(callee, args, atoms),
            Node::Match(pattern, value) => {
                let mut names = Vec::new();
                pattern.declared(&mut names);
                if names.is_empty() {
                    return self.value(value, atoms);
                }
                let value = self.merge(value);
                self.bind(&names, &value, expr.line);
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            Node::Body(items) => {
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
            }
            Node::Case(of, clauses) => self.choose(of, clauses, expr.line, Some(atoms)),
            Node::Try(parts) => self.attempt(parts, Some(atoms)),
            Node::Fun(clauses) => self.closure(clauses, expr, atoms),
            Node::Refer(name) => self.refer(name, atoms),
            Node::Function(_) | Node::Attribute(..) => self.statement(expr),
        }
    }

    /// `X <- list` stores into `X`; anything else after the `||` is a condition.
    fn part(&mut self, part: &Expr) {
        match &part.node {
            Node::Generator(pattern, list) => {
                let value = self.merge(list);
                self.store(pattern, &value, part.line);
            }
            _ => self.plain(part),
        }
    }

    /// One expression belongs to the function around it; more is a function of
    /// its own.
    fn closure(&mut self, clauses: &[Clause], expr: &Expr, atoms: &mut Vec<String>) {
        let name = clauses.first().and_then(Clause::name);
        if let ([Clause { tests, body: Some(body), .. }], None) = (clauses, name) {
            if let Some(result) = single(body).filter(|_| tests.is_empty()) {
                return self.value(result, atoms);
            }
        }
        if clauses.is_empty() {
            return;
        }
        self.define(name.map_or_else(|| format!("<anonymous>@{}", expr.line), str::to_string), clauses, expr);
    }

    /// `fun f/1`, `fun m:f/1`
    fn refer(&mut self, name: &Expr, atoms: &mut Vec<String>) {
        match &name.node {
            Node::Atom(name) => atoms.push(atom(name)),
            Node::Remote(module, function) => match function.name() {
                Some(function) => {
                    let path = self.path(module, function, name.line);
                    atoms.push(atom(&path));
                }
                None => self.value(name, atoms),
            },
            _ => self.value(name, atoms),
        }
    }

    /// The path of a function of `module`.
    fn path(&mut self, module: &Expr, function: &str, line: u32) -> String {
        match &module.bare().node {
            Node::Atom(name) if self.module.as_ref() == Some(name) => function.to_string(),
            Node::Macro(name) if name == "MODULE" => function.to_string(),
            Node::Atom(name) => {
                self.uses(name, line);
                format!("{name}.{function}")
            }
            Node::Variable(name) | Node::Macro(name) => format!("{name}.{function}"),
            _ => format!(".{function}"),
        }
    }

    fn called(&mut self, callee: &Expr, args: &[Expr], atoms: &mut Vec<String>) {
        let callee = callee.bare();
        let (path, receiver, line) = match (&callee.node, callee.name()) {
            (_, Some(name)) => (name.to_string(), "0".to_string(), callee.line),
            (Node::Remote(module, function), _) if function.name().is_some() => {
                let path = self.path(module, function.name().unwrap_or_default(), callee.line);
                (path, self.merge(module), function.line)
            }
            // `(f(X))(Y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let args: Vec<String> = args.iter().map(|arg| self.merge(arg)).collect();
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", args.join(",")));
    }
}
