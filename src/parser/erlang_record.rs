//! What an Erlang module records: one writer for both readers.
//!
//! A function is one symbol for each arity, with an arm for each clause. What a
//! pattern stores into comes from what is matched against it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::erlang_tree::{Clause, Expr, Node, Try};
use super::r_record::{atom, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use crate::json::push_string;

/// The macros the compiler defines, which are constants.
const PREDEFINED: &[&str] = &[
    "MODULE", "MODULE_STRING", "FILE", "LINE", "MACHINE", "FUNCTION_NAME", "FUNCTION_ARITY", "OTP_RELEASE", "FEATURE_AVAILABLE",
    "FEATURE_ENABLED",
];

#[derive(PartialEq, Eq)]
enum MacroTarget {
    SelfModule,
    Module(String),
    Ambiguous,
}

pub(crate) struct Writer {
    module: Option<String>,
    /// The modules already recorded as used by this one.
    used: HashSet<String>,
    exports: HashMap<String, Vec<usize>>,
    /// Same-file `-define(MOD, atom/?MODULE).` aliases for remote calls.
    macros: HashMap<String, MacroTarget>,
    /// `-compile(export_all)`
    open: bool,
    /// Reusable buffer for formatting events.
    buf: String,
}

struct Pass<'w, 's, S: Sink> {
    w: &'w mut Writer,
    sink: &'s mut S,
}

/// The one expression a body consists of, unless it is read part by part.
fn single<'a>(body: &'a Expr<'a>) -> Option<&'a Expr<'a>> {
    match &body.node {
        Node::Body(items) => {
            let only = items.first().filter(|_| items.len() == 1)?;
            (!matches!(only.node, Node::Match(..) | Node::Case(..) | Node::Try(_) | Node::Body(_))).then_some(only)
        }
        _ => None,
    }
}

/// `-export([f/1])`
fn exported<'a>(item: &'a Expr<'_>) -> Option<(&'a str, usize)> {
    match &item.node {
        Node::Merge(sides) => match (&sides[0].node, &sides.get(1)?.node) {
            (Node::Atom(name) | Node::Macro(name), Node::Number(arity)) => Some((name.as_ref(), *arity)),
            _ => None,
        },
        _ => None,
    }
}

fn items<'a>(expr: &'a Expr<'a>) -> &'a [Expr<'a>] {
    match &expr.node {
        Node::List(items) => items,
        _ => std::slice::from_ref(expr),
    }
}

/// The variable that is a whole parameter: `X`, `#r{} = X`.
fn whole<'a>(arg: &'a Expr<'_>) -> Option<&'a str> {
    match &arg.node {
        Node::Variable(name) if name != "_" => Some(name.as_ref()),
        Node::Match(left, right) => whole(left).or_else(|| whole(right)),
        _ => None,
    }
}

/// Fast Erlang-local merge of value atoms without allocating on 0 or 1 item.
fn merged_erl(mut atoms: Vec<String>) -> Cow<'static, str> {
    if atoms.is_empty() {
        return Cow::Borrowed("0");
    }
    if atoms.len() == 1 {
        return Cow::Owned(atoms.swap_remove(0));
    }
    let mut unique: Vec<String> = Vec::with_capacity(atoms.len());
    if atoms.len() <= 8 {
        for item in atoms {
            if !unique.iter().any(|seen| seen == &item) {
                unique.push(item);
            }
        }
    } else {
        let mut seen = HashSet::with_capacity(atoms.len());
        for item in atoms {
            if seen.insert(item.clone()) {
                unique.push(item);
            }
        }
    }
    if unique.len() == 1 {
        return Cow::Owned(unique.swap_remove(0));
    }
    let cap: usize = 8 + unique.iter().map(|s| s.len() + 1).sum::<usize>();
    let mut out = String::with_capacity(cap);
    out.push_str("[\"m\",[");
    for (i, item) in unique.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(item);
    }
    out.push_str("]]");
    Cow::Owned(out)
}

impl Writer {
    pub(crate) fn new() -> Self {
        Writer {
            module: None,
            used: HashSet::new(),
            exports: HashMap::new(),
            macros: HashMap::new(),
            open: false,
            buf: String::with_capacity(128),
        }
    }

    pub(crate) fn form<S: Sink>(&mut self, sink: &mut S, form: &Expr<'_>) {
        Pass { w: self, sink }.statement(form);
    }

    pub(crate) fn finish<S: Sink>(self, sink: &mut S) {
        // Who includes a header has all that is in it.
        let open = self.open || self.module.is_none();
        let exports = self.exports;
        for symbol in &mut sink.facts().symbols {
            if open || exports.get(symbol.name.as_str()).is_some_and(|arities| arities.contains(&symbol.params.len())) {
                symbol.visibility = VIS_PUBLIC;
            }
        }
    }
}

impl<S: Sink> Pass<'_, '_, S> {
    /// Reads an expression for its events.
    fn statement(&mut self, expr: &Expr<'_>) {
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

    fn attribute(&mut self, name: &str, args: &[Expr<'_>], line: u32) {
        let first = args.first().and_then(Expr::name);
        match name {
            "module" => self.w.module = first.map(str::to_string),
            "export" => {
                for (fname, arity) in args.iter().flat_map(items).filter_map(exported) {
                    let entry = self.w.exports.entry(fname.to_string()).or_default();
                    if !entry.contains(&arity) {
                        entry.push(arity);
                    }
                }
            }
            "compile" => {
                self.w.open |= args.iter().flat_map(items).any(|option| option.name() == Some("export_all"));
            }
            "behaviour" | "behavior" => first.into_iter().for_each(|module| self.uses(module, line)),
            "include" | "include_lib" => {
                if let Some(Expr { node: Node::Text(path), .. }) = args.first() {
                    let module = String::from_utf8_lossy(path).trim_matches('"').to_string();
                    let import = Import { line, module, kind: IMPORT_STAR, ..Import::default() };
                    self.sink.facts().imports.push(import);
                }
            }
            "import" => {
                let Some(module) = first else { return };
                let names = args[1..].iter().flat_map(items).filter_map(exported);
                let imports = names.map(|(name, _)| Import {
                    line,
                    module: module.to_string(),
                    alias: name.to_string(),
                    name: name.to_string(),
                    kind: IMPORT_MODULE,
                });
                self.sink.facts().imports.extend(imports);
            }
            "define" => {
                if args.len() == 2 {
                    if let Some(macro_name) = args[0].name() {
                        let target = match &args[1].bare().node {
                            Node::Atom(target) => MacroTarget::Module(target.to_string()),
                            Node::Macro(target) if target == "MODULE" => MacroTarget::SelfModule,
                            _ => MacroTarget::Ambiguous,
                        };
                        match self.w.macros.get_mut(macro_name) {
                            Some(existing) if *existing != target => *existing = MacroTarget::Ambiguous,
                            Some(_) => {}
                            None => {
                                self.w.macros.insert(macro_name.to_string(), target);
                            }
                        }
                    }
                }
                args.iter().skip(1).for_each(|value| self.plain(value));
            }
            "record" => {
                for arg in args {
                    match &arg.node {
                        // OTP 28 native record: `-record #name{field = default()}.`
                        Node::Record(_, fields) => {
                            for field in fields {
                                if let Node::Pair(_, value) = &field.node {
                                    self.plain(value);
                                }
                            }
                        }
                        // Classic record: `-record(name, {field = default()}).`
                        _ => {
                            for field in items(arg) {
                                if let Node::Match(_, value) = &field.node {
                                    self.plain(value);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// A call to `module:f` finds the module by its name, without an import.
    fn uses(&mut self, module: &str, line: u32) {
        if !self.w.used.contains(module) {
            let owned = module.to_string();
            self.w.used.insert(owned.clone());
            let import = Import { line, module: owned.clone(), alias: owned, kind: IMPORT_MODULE, ..Import::default() };
            self.sink.facts().imports.push(import);
        }
    }

    fn function(&mut self, clauses: &[Clause<'_>], expr: &Expr<'_>) {
        let named = clauses.iter().find_map(|clause| clause.body.as_ref().and_then(|_| clause.name()));
        match named {
            Some(name) => self.define(name.to_string(), clauses, expr),
            None => clauses.iter().flat_map(|clause| clause.head.iter().chain(&clause.body)).for_each(|part| self.statement(part)),
        }
    }

    fn define(&mut self, name: String, clauses: &[Clause<'_>], expr: &Expr<'_>) {
        let arity = clauses.iter().map(|clause| clause.args().len()).max().unwrap_or(0);
        let named = |at: usize| clauses.iter().find_map(|clause| whole(clause.args().get(at)?));
        let params: Vec<String> = (0..arity).map(|at| named(at).unwrap_or("_").to_string()).collect();
        self.sink.open_in(name, String::new(), params.clone(), expr.line);
        for (at, clause) in clauses.iter().enumerate() {
            self.fork(at, clauses.len() > 1);
            for (param, arg) in params.iter().zip(clause.args()) {
                let mut names = Vec::new();
                arg.declared(&mut names);
                names.retain(|name| *name != param.as_str());
                if !names.is_empty() {
                    let value = if param == "_" { Cow::Borrowed("0") } else { Cow::Owned(atom(param)) };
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
    fn result(&mut self, body: &Expr<'_>) {
        let value = self.merge(body);
        let last = match &body.node {
            Node::Body(items) => items.last().map_or(body.line, |last| last.line),
            _ => body.line,
        };
        if value != "0" {
            self.w.buf.clear();
            let _ = write!(self.w.buf, "[\"r\",{last},{value}]");
            self.sink.event(&self.w.buf);
        }
    }

    fn plain(&mut self, expr: &Expr<'_>) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.w.buf.clear();
            let _ = write!(self.w.buf, "[\"x\",{line},{value}]");
            self.sink.event(&self.w.buf);
        }
    }

    fn bind(&mut self, names: &[&str], value: &str, line: u32) {
        self.w.buf.clear();
        let _ = write!(self.w.buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.w.buf.push(',');
            }
            push_string(&mut self.w.buf, name);
        }
        let _ = write!(self.w.buf, "],{value},0]");
        self.sink.event(&self.w.buf);
    }

    /// `pattern = value`. One without a variable only compares.
    fn store(&mut self, pattern: &Expr<'_>, value: &str, line: u32) {
        let mut names = Vec::new();
        pattern.declared(&mut names);
        match names.is_empty() {
            true => self.effect(value, line),
            false => self.bind(&names, value, line),
        }
    }

    /// The clauses of a `case`, an `if` or a `receive`. Their values go to
    /// `atoms`, or are events of their arm.
    fn choose(&mut self, of: &Expr<'_>, clauses: &[Clause<'_>], line: u32, atoms: Option<&mut Vec<String>>) {
        let value = self.merge(of);
        self.arms(&value, clauses, line, atoms);
    }

    fn arms(&mut self, value: &str, clauses: &[Clause<'_>], line: u32, mut atoms: Option<&mut Vec<String>>) {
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

    fn arm(&mut self, clause: &Clause<'_>, value: &str, atoms: Option<&mut Vec<String>>) {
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

    fn read(&mut self, body: &Expr<'_>, atoms: Option<&mut Vec<String>>) {
        match atoms {
            Some(atoms) => self.value(body, atoms),
            None => self.statement(body),
        }
    }

    fn attempt(&mut self, parts: &Try<'_>, mut atoms: Option<&mut Vec<String>>) {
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

    fn merge(&mut self, expr: &Expr<'_>) -> Cow<'static, str> {
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        merged_erl(atoms)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr<'_>, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Number(_) | Node::Text(_) | Node::Atom(_) => {}
            Node::Variable(name) if name == "_" => {}
            Node::Macro(name) if PREDEFINED.contains(&name.as_ref()) => {}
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
                Node::Variable(name) => {
                    let mut path = String::with_capacity(name.len() + 1 + field.len());
                    path.push_str(name);
                    path.push('.');
                    path.push_str(field);
                    atoms.push(atom(&path));
                }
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

    /// `X <- list` or `K := V <- map` stores into its pattern; anything else
    /// after the `||` is a condition.
    fn part(&mut self, part: &Expr<'_>) {
        match &part.node {
            Node::Generator(pattern, list) => {
                let value = self.merge(list);
                if let Node::Pair(key, val) = &pattern.bare().node {
                    let mut names = Vec::new();
                    key.declared(&mut names);
                    val.declared(&mut names);
                    if names.is_empty() {
                        self.effect(&value, part.line);
                    } else {
                        self.bind(&names, &value, part.line);
                    }
                } else {
                    self.store(pattern, &value, part.line);
                }
            }
            _ => self.plain(part),
        }
    }

    /// One expression belongs to the function around it; more is a function of
    /// its own.
    fn closure(&mut self, clauses: &[Clause<'_>], expr: &Expr<'_>, atoms: &mut Vec<String>) {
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
    fn refer(&mut self, name: &Expr<'_>, atoms: &mut Vec<String>) {
        match &name.node {
            Node::Atom(name) => atoms.push(atom(name)),
            Node::Remote(module, function) => match function.name() {
                Some(function) => {
                    let (path, _) = self.path(module, function, name.line);
                    atoms.push(atom(&path));
                }
                None => self.value(name, atoms),
            },
            _ => self.value(name, atoms),
        }
    }

    /// The path of a function of `module`, and whether `module` resolved statically.
    fn path(&mut self, module: &Expr<'_>, function: &str, line: u32) -> (String, bool) {
        match &module.bare().node {
            Node::Atom(name) if self.w.module.as_deref() == Some(name.as_ref()) => (function.to_string(), true),
            Node::Macro(name) if name == "MODULE" => (function.to_string(), true),
            Node::Macro(name) => match self.w.macros.get(name.as_ref()) {
                Some(MacroTarget::SelfModule) => (function.to_string(), true),
                Some(MacroTarget::Module(target)) => {
                    let target = target.clone();
                    if self.w.module.as_deref() == Some(target.as_str()) {
                        (function.to_string(), true)
                    } else {
                        self.uses(&target, line);
                        (format!("{target}.{function}"), true)
                    }
                }
                _ => (format!("{name}.{function}"), false),
            },
            Node::Atom(name) => {
                self.uses(name, line);
                (format!("{name}.{function}"), true)
            }
            Node::Variable(name) => (format!("{name}.{function}"), false),
            _ => (format!(".{function}"), false),
        }
    }

    fn called(&mut self, callee: &Expr<'_>, args: &[Expr<'_>], atoms: &mut Vec<String>) {
        let callee = callee.bare();
        let (path, receiver, line) = match (&callee.node, callee.name()) {
            (_, Some(name)) => (name.to_string(), Cow::Borrowed("0"), callee.line),
            (Node::Remote(module, function), _) if function.name().is_some() => {
                let (path, resolved) = self.path(module, function.name().unwrap_or_default(), callee.line);
                let recv = if resolved { Cow::Borrowed("0") } else { self.merge(module) };
                (path, recv, function.line)
            }
            // `(f(X))(Y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let mut out = String::with_capacity(16 + receiver.len() + args.len() * 4);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            let val = self.merge(arg);
            out.push_str(&val);
        }
        out.push_str("]]");
        atoms.push(out);
    }
}
