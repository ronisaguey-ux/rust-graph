//! What an Erlang module records: one writer for both readers.
//!
//! A function is one symbol for each arity, with an arm for each clause. What a
//! pattern stores into comes from what is matched against it.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use super::erlang_tree::{Clause, Expr, Node, Try};
use super::r_record::{atom, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};
use crate::json::push_string;

#[inline]
fn push_u32(out: &mut String, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    for &b in &buf[i..] {
        out.push(b as char);
    }
}

#[inline]
fn push_usize(out: &mut String, mut n: usize) {
    let mut buf = [0u8; 20];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    for &b in &buf[i..] {
        out.push(b as char);
    }
}

/// The macros the compiler defines, which are constants.
#[inline]
fn is_predefined(name: &str) -> bool {
    matches!(
        name,
        "MODULE"
            | "MODULE_STRING"
            | "FILE"
            | "LINE"
            | "MACHINE"
            | "FUNCTION_NAME"
            | "FUNCTION_ARITY"
            | "OTP_RELEASE"
            | "FEATURE_AVAILABLE"
            | "FEATURE_ENABLED"
    )
}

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
    /// Exported arities `< 64` per function name as a bitmask (avoids per-name `Vec` allocs).
    exports: HashMap<String, u64>,
    /// Rare exported arities `>= 64`.
    exports_wide: Vec<(String, usize)>,
    /// Same-file `-define(MOD, atom/?MODULE).` aliases for remote calls.
    macros: HashMap<String, MacroTarget>,
    /// `-compile(export_all)`
    open: bool,
    /// Reusable buffer for formatting events.
    buf: String,
    /// Reusable value-atom stack shared across recursive `merge` calls.
    atoms: Vec<String>,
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

/// Fast Erlang-local merge of value atoms in `atoms[base..]`, truncating back to `base`.
fn merged_erl_tail(atoms: &mut Vec<String>, base: usize) -> Cow<'static, str> {
    let len = atoms.len() - base;
    if len == 0 {
        return Cow::Borrowed("0");
    }
    if len == 1 {
        return Cow::Owned(atoms.pop().unwrap());
    }
    let mut write = base;
    if len <= 8 {
        for read in base..atoms.len() {
            let dup = atoms[base..write].iter().any(|seen| seen == &atoms[read]);
            if !dup {
                if write != read {
                    atoms.swap(write, read);
                }
                write += 1;
            }
        }
    } else {
        let mut seen: HashSet<String> = HashSet::with_capacity(len);
        for read in base..atoms.len() {
            if seen.insert(atoms[read].clone()) {
                if write != read {
                    atoms.swap(write, read);
                }
                write += 1;
            }
        }
    }
    atoms.truncate(write);
    if atoms.len() - base == 1 {
        return Cow::Owned(atoms.pop().unwrap());
    }
    let cap: usize = 8 + atoms[base..].iter().map(|s| s.len() + 1).sum::<usize>();
    let mut out = String::with_capacity(cap);
    out.push_str("[\"m\",[");
    for (i, item) in atoms[base..].iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(item);
    }
    out.push_str("]]");
    atoms.truncate(base);
    Cow::Owned(out)
}

impl Writer {
    pub(crate) fn new() -> Self {
        Writer {
            module: None,
            used: HashSet::new(),
            exports: HashMap::new(),
            exports_wide: Vec::new(),
            macros: HashMap::new(),
            open: false,
            buf: String::with_capacity(128),
            atoms: Vec::with_capacity(32),
        }
    }

    pub(crate) fn form<S: Sink>(&mut self, sink: &mut S, form: &Expr<'_>) {
        Pass { w: self, sink }.statement(form);
    }

    pub(crate) fn finish<S: Sink>(self, sink: &mut S) {
        // Who includes a header has all that is in it.
        let open = self.open || self.module.is_none();
        let exports = self.exports;
        let exports_wide = self.exports_wide;
        for symbol in &mut sink.facts().symbols {
            let arity = symbol.params.len();
            let exported = if arity < 64 {
                exports.get(symbol.name.as_str()).is_some_and(|&mask| (mask & (1u64 << arity)) != 0)
            } else {
                exports_wide.iter().any(|(name, a)| *a == arity && name == symbol.name.as_str())
            };
            if open || exported {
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
            Node::Case(of, clauses) => self.choose(of, clauses, expr.line, false),
            Node::Try(parts) => self.attempt(parts, false),
            _ => self.plain(expr),
        }
    }

    fn attribute(&mut self, name: &str, args: &[Expr<'_>], line: u32) {
        let first = args.first().and_then(Expr::name);
        match name {
            "module" => self.w.module = first.map(str::to_string),
            "export" => {
                for (fname, arity) in args.iter().flat_map(items).filter_map(exported) {
                    if arity < 64 {
                        if let Some(mask) = self.w.exports.get_mut(fname) {
                            *mask |= 1u64 << arity;
                        } else {
                            self.w.exports.insert(fname.to_string(), 1u64 << arity);
                        }
                    } else if !self.w.exports_wide.iter().any(|(n, a)| *a == arity && n == fname) {
                        self.w.exports_wide.push((fname.to_string(), arity));
                    }
                }
            }
            "compile" => self.compile_options(args, line),
            "on_load" => {
                for (fname, _) in args.iter().flat_map(items).filter_map(exported) {
                    let index = self.sink.call(fname.to_string(), line);
                    self.w.buf.clear();
                    self.w.buf.push_str("[\"x\","); push_u32(&mut self.w.buf, line); self.w.buf.push_str(",[\"c\","); push_usize(&mut self.w.buf, index); self.w.buf.push_str(",0,[]]]");
                    self.sink.event(&self.w.buf);
                }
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

    /// `-compile(export_all)`, `-compile({parse_transform, Mod})`, and nested option lists.
    fn compile_options(&mut self, options: &[Expr<'_>], line: u32) {
        for option in options {
            let option = option.bare();
            if option.name() == Some("export_all") {
                self.w.open = true;
            } else if let Node::List(inner) = &option.node {
                if let [first, second] = inner.as_slice() {
                    if first.name() == Some("parse_transform") {
                        if let Node::Atom(module) = &second.bare().node {
                            self.uses(module, line);
                            continue;
                        }
                    }
                }
                self.compile_options(inner, line);
            }
        }
    }

    /// Expressions evaluated while matching a pattern: binary segment sizes
    /// (`<<Name:Size/binary>>`) and map pattern keys (`#{Key := Val}`).
    fn pattern_reads(&mut self, pattern: &Expr<'_>) {
        match &pattern.node {
            Node::Binary(items) => {
                for item in items {
                    if let Some(size) = item.size_expr() {
                        self.plain(size);
                    }
                    self.pattern_reads(item.sized());
                }
            }
            Node::Record(_, items) => items.iter().for_each(|item| self.pattern_reads(item)),
            Node::Pair(key, value) => {
                self.plain(key);
                self.pattern_reads(value);
            }
            Node::Merge(items) | Node::List(items) | Node::Group(items) => {
                items.iter().for_each(|item| self.pattern_reads(item));
            }
            Node::Match(left, right) | Node::Remote(left, right) => {
                self.pattern_reads(left);
                self.pattern_reads(right);
            }
            Node::Call(callee, args) if matches!(callee.node, Node::Macro(_)) => {
                args.iter().for_each(|arg| self.pattern_reads(arg));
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
                if let Node::Variable(name) = &arg.node {
                    if name != "_" && name.as_ref() != param.as_str() {
                        let value = if param == "_" { Cow::Borrowed("0") } else { Cow::Owned(atom(param)) };
                        self.bind(&[name.as_ref()], &value, arg.line);
                    }
                    continue;
                }
                self.pattern_reads(arg);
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
            self.w.buf.push_str("[\"r\","); push_u32(&mut self.w.buf, last); self.w.buf.push(','); self.w.buf.push_str(&value); self.w.buf.push(']');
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
            self.w.buf.push_str("[\"x\","); push_u32(&mut self.w.buf, line); self.w.buf.push(','); self.w.buf.push_str(value); self.w.buf.push(']');
            self.sink.event(&self.w.buf);
        }
    }

    fn bind(&mut self, names: &[&str], value: &str, line: u32) {
        self.w.buf.clear();
        self.w.buf.push_str("[\"a\","); push_u32(&mut self.w.buf, line); self.w.buf.push_str(",[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                self.w.buf.push(',');
            }
            push_string(&mut self.w.buf, name);
        }
        self.w.buf.push_str("],"); self.w.buf.push_str(value); self.w.buf.push_str(",0]");
        self.sink.event(&self.w.buf);
    }

    /// `pattern = value`. One without a variable only compares.
    fn store(&mut self, pattern: &Expr<'_>, value: &str, line: u32) {
        if let Node::Variable(name) = &pattern.node {
            if name == "_" {
                self.effect(value, line);
            } else {
                self.bind(&[name.as_ref()], value, line);
            }
            return;
        }
        self.pattern_reads(pattern);
        let mut names = Vec::new();
        pattern.declared(&mut names);
        match names.is_empty() {
            true => self.effect(value, line),
            false => self.bind(&names, value, line),
        }
    }

    /// The clauses of a `case`, an `if` or a `receive`. Their values go to
    /// `self.w.atoms` when `collect` is true, or are events of their arm.
    fn choose(&mut self, of: &Expr<'_>, clauses: &[Clause<'_>], line: u32, collect: bool) {
        let value = self.merge(of);
        self.arms(&value, clauses, line, collect);
    }

    fn arms(&mut self, value: &str, clauses: &[Clause<'_>], line: u32, collect: bool) {
        let mut names = Vec::new();
        clauses.iter().filter_map(|clause| clause.head.as_ref()).for_each(|head| head.declared(&mut names));
        if names.is_empty() {
            self.effect(value, line);
        }
        for (at, clause) in clauses.iter().enumerate() {
            self.fork(at, true);
            self.arm(clause, value, collect);
        }
        if !clauses.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    fn arm(&mut self, clause: &Clause<'_>, value: &str, collect: bool) {
        if let Some(head) = &clause.head {
            if let Node::Variable(name) = &head.node {
                if name != "_" {
                    self.bind(&[name.as_ref()], value, head.line);
                }
            } else {
                self.pattern_reads(head);
                let mut names = Vec::new();
                head.declared(&mut names);
                if !names.is_empty() {
                    self.bind(&names, value, head.line);
                }
            }
        }
        clause.tests.iter().for_each(|test| self.plain(test));
        if let Some(body) = &clause.body {
            self.read(body, collect);
        }
    }

    fn read(&mut self, body: &Expr<'_>, collect: bool) {
        if collect {
            self.value(body);
        } else {
            self.statement(body);
        }
    }

    fn attempt(&mut self, parts: &Try<'_>, collect: bool) {
        self.sink.event("[\"b\"]");
        if parts.arms.is_empty() {
            self.read(&parts.body, collect);
        } else {
            self.choose(&parts.body, &parts.arms, parts.body.line, collect);
        }
        for handler in &parts.handlers {
            self.sink.event("[\"e\"]");
            self.arm(handler, "0", collect);
        }
        if let Some(last) = &parts.last {
            self.sink.event("[\"e\"]");
            self.statement(last);
        }
        self.sink.event("[\"j\"]");
    }

    fn merge(&mut self, expr: &Expr<'_>) -> Cow<'static, str> {
        let base = self.w.atoms.len();
        self.value(expr);
        merged_erl_tail(&mut self.w.atoms, base)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr<'_>) {
        match &expr.node {
            Node::Constant | Node::Number(_) | Node::Text(_) | Node::Atom(_) => {}
            Node::Variable(name) if name == "_" => {}
            Node::Macro(name) if is_predefined(name) => {}
            Node::Variable(name) | Node::Macro(name) => self.w.atoms.push(atom(name)),
            Node::Merge(items) | Node::List(items) | Node::Group(items) | Node::Binary(items) => {
                items.iter().for_each(|item| self.value(item));
            }
            Node::Comprehension(results, parts) => {
                parts.iter().for_each(|part| self.part(part));
                results.iter().for_each(|result| self.value(result));
            }
            Node::Record(base, items) => {
                base.iter().for_each(|base| self.value(base));
                items.iter().for_each(|item| self.value(item));
            }
            Node::Field(base, field) => match &base.bare().node {
                Node::Variable(name) => {
                    let mut out = String::with_capacity(name.len() + field.len() + 10);
                    out.push_str("[\"n\",");
                    if name.bytes().all(|b| b >= 0x20 && b != b'"' && b != b'\\')
                        && field.bytes().all(|b| b >= 0x20 && b != b'"' && b != b'\\')
                    {
                        out.push('"');
                        out.push_str(name);
                        out.push('.');
                        out.push_str(field);
                        out.push_str("\"]");
                    } else {
                        let mut path = String::with_capacity(name.len() + 1 + field.len());
                        path.push_str(name);
                        path.push('.');
                        path.push_str(field);
                        push_string(&mut out, &path);
                        out.push(']');
                    }
                    self.w.atoms.push(out);
                }
                _ => self.value(base),
            },
            Node::Remote(left, right) | Node::Pair(left, right) | Node::Generator(left, right) => {
                self.value(left);
                self.value(right);
            }
            Node::Call(callee, args) => self.called(callee, args),
            Node::Match(pattern, value) => {
                if let Node::Variable(name) = &pattern.node {
                    if name == "_" {
                        return self.value(value);
                    }
                    let value = self.merge(value);
                    self.bind(&[name.as_ref()], &value, expr.line);
                    self.w.atoms.push(atom(name));
                    return;
                }
                self.pattern_reads(pattern);
                let mut names = Vec::new();
                pattern.declared(&mut names);
                if names.is_empty() {
                    return self.value(value);
                }
                let value = self.merge(value);
                self.bind(&names, &value, expr.line);
                self.w.atoms.extend(names.iter().map(|name| atom(name)));
            }
            Node::Body(items) => {
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last);
                }
            }
            Node::Case(of, clauses) => self.choose(of, clauses, expr.line, true),
            Node::Try(parts) => self.attempt(parts, true),
            Node::Fun(clauses) => self.closure(clauses, expr),
            Node::Refer(name) => self.refer(name),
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
                    self.pattern_reads(key);
                    self.pattern_reads(val);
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
    fn closure(&mut self, clauses: &[Clause<'_>], expr: &Expr<'_>) {
        let name = clauses.first().and_then(Clause::name);
        if let ([Clause { tests, body: Some(body), .. }], None) = (clauses, name) {
            if let Some(result) = single(body).filter(|_| tests.is_empty()) {
                return self.value(result);
            }
        }
        if clauses.is_empty() {
            return;
        }
        self.define(name.map_or_else(|| format!("<anonymous>@{}", expr.line), str::to_string), clauses, expr);
    }

    /// `fun f/1`, `fun m:f/1`
    fn refer(&mut self, name: &Expr<'_>) {
        match &name.node {
            Node::Atom(name) => self.w.atoms.push(atom(name)),
            Node::Remote(module, function) => match function.name() {
                Some(function) => {
                    let (path, _) = self.path(module, function, name.line);
                    self.w.atoms.push(atom(&path));
                }
                None => self.value(name),
            },
            _ => self.value(name),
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

    fn called(&mut self, callee: &Expr<'_>, args: &[Expr<'_>]) {
        let callee = callee.bare();
        let (path, receiver, line) = match (&callee.node, callee.name()) {
            (_, Some(name)) => (name.to_string(), Cow::Borrowed("0"), callee.line),
            // `Mod:Fun(Args)` where `Fun` is a runtime variable: record module use
            // and read `Mod`, `Fun`, and `Args` instead of emitting a fake static callee.
            (Node::Remote(module, function), _) if matches!(function.bare().node, Node::Variable(_)) => {
                let resolved = match &module.bare().node {
                    Node::Atom(name) => {
                        if self.w.module.as_deref() != Some(name.as_ref()) {
                            self.uses(name, callee.line);
                        }
                        true
                    }
                    Node::Macro(name) if name == "MODULE" => true,
                    Node::Macro(name) => match self.w.macros.get(name.as_ref()) {
                        Some(MacroTarget::SelfModule) => true,
                        Some(MacroTarget::Module(target)) => {
                            let target = target.clone();
                            if self.w.module.as_deref() != Some(target.as_str()) {
                                self.uses(&target, callee.line);
                            }
                            true
                        }
                        _ => false,
                    },
                    _ => false,
                };
                if !resolved {
                    self.value(module);
                }
                self.value(function);
                args.iter().for_each(|arg| self.value(arg));
                return;
            }
            (Node::Remote(module, function), _) if function.name().is_some() => {
                let (path, resolved) = self.path(module, function.name().unwrap_or_default(), callee.line);
                let recv = if resolved { Cow::Borrowed("0") } else { self.merge(module) };
                (path, recv, function.line)
            }
            // `(f(X))(Y)`: what is called has no name to follow.
            _ => {
                self.value(callee);
                args.iter().for_each(|arg| self.value(arg));
                return;
            }
        };
        let mfa = mfa_slots(&path, args)
            .and_then(|(m, f, a)| self.static_mfa(&args[m], &args[f]).map(|(p, l)| (p, l, a)));
        let index = self.sink.call(path, line);
        let mut out = String::with_capacity(16 + receiver.len() + args.len() * 4);
        out.push_str("[\"c\","); push_usize(&mut out, index); out.push(','); out.push_str(&receiver); out.push_str(",[");
        for (i, arg) in args.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            if let Some((ref mfa_path, mfa_line, args_slot)) = mfa {
                if i == args_slot {
                    let mfa_index = self.sink.call(mfa_path.clone(), mfa_line);
                    out.push_str("[\"c\","); push_usize(&mut out, mfa_index); out.push_str(",0,[");
                    match &arg.bare().node {
                        Node::List(items) => {
                            for (j, item) in items.iter().enumerate() {
                                if j > 0 {
                                    out.push(',');
                                }
                                let val = self.merge(item);
                                out.push_str(&val);
                            }
                        }
                        _ => {
                            let val = self.merge(arg);
                            out.push_str(&val);
                        }
                    }
                    out.push_str("]]");
                    continue;
                }
            }
            let val = self.merge(arg);
            out.push_str(&val);
        }
        out.push_str("]]");
        self.w.atoms.push(out);
    }

    /// Resolves a statically named `(Module, Function)` pair in an MFA dispatcher
    /// (`apply`, `spawn*`, `proc_lib:*`, `rpc:*`, `erpc:*`, `timer:*`).
    fn static_mfa(&mut self, module: &Expr<'_>, function: &Expr<'_>) -> Option<(String, u32)> {
        let Node::Atom(fname) = &function.bare().node else { return None };
        let is_static = match &module.bare().node {
            Node::Atom(_) => true,
            Node::Macro(name) if name == "MODULE" => true,
            Node::Macro(name) => matches!(
                self.w.macros.get(name.as_ref()),
                Some(MacroTarget::SelfModule | MacroTarget::Module(_))
            ),
            _ => false,
        };
        if !is_static {
            return None;
        }
        let (path, resolved) = self.path(module, fname, module.line);
        resolved.then_some((path, function.line))
    }
}

/// Argument indices `(module, function, args)` for standard Erlang/OTP MFA
/// dispatchers (`apply/3`, `spawn*/3..5`, `proc_lib:*`, `rpc:*`, `erpc:*`, `timer:*`).
#[inline]
fn mfa_slots(path: &str, args: &[Expr<'_>]) -> Option<(usize, usize, usize)> {
    let n = args.len();
    if !(3..=6).contains(&n) || !matches!(path.as_bytes().first(), Some(b'a' | b'e' | b'p' | b'r' | b's' | b't')) {
        return None;
    }
    match (path, n) {
        ("apply" | "erlang.apply", 3) => Some((0, 1, 2)),
        (
            "spawn"
            | "erlang.spawn"
            | "spawn_link"
            | "erlang.spawn_link"
            | "spawn_monitor"
            | "erlang.spawn_monitor"
            | "proc_lib.spawn"
            | "proc_lib.spawn_link",
            3,
        ) => Some((0, 1, 2)),
        (
            "spawn"
            | "erlang.spawn"
            | "spawn_link"
            | "erlang.spawn_link"
            | "spawn_monitor"
            | "erlang.spawn_monitor"
            | "proc_lib.spawn"
            | "proc_lib.spawn_link",
            4,
        ) => Some((1, 2, 3)),
        ("spawn_opt" | "erlang.spawn_opt" | "proc_lib.spawn_opt", 4) => Some((0, 1, 2)),
        ("spawn_opt" | "erlang.spawn_opt" | "proc_lib.spawn_opt", 5) => Some((1, 2, 3)),
        ("spawn_request" | "erlang.spawn_request", 3) => Some((0, 1, 2)),
        ("spawn_request" | "erlang.spawn_request", 4) => {
            if matches!(args[2].bare().node, Node::Atom(_)) && matches!(args[3].bare().node, Node::List(_)) {
                Some((1, 2, 3))
            } else if matches!(args[1].bare().node, Node::Atom(_)) && matches!(args[2].bare().node, Node::List(_)) {
                Some((0, 1, 2))
            } else {
                None
            }
        }
        ("spawn_request" | "erlang.spawn_request", 5) => Some((1, 2, 3)),
        ("proc_lib.start" | "proc_lib.start_link" | "proc_lib.start_monitor", 3..=5) => Some((0, 1, 2)),
        ("rpc.call" | "rpc.block_call" | "erpc.call" | "erpc.multicall", 4 | 5) => Some((1, 2, 3)),
        ("rpc.cast" | "rpc.async_call" | "erpc.cast" | "erpc.multicast", 4) => Some((1, 2, 3)),
        ("erpc.send_request", 4 | 6) => Some((1, 2, 3)),
        ("rpc.multicall", 3) => Some((0, 1, 2)),
        ("rpc.multicall", 4) => {
            if matches!(args[2].bare().node, Node::Atom(_)) && matches!(args[3].bare().node, Node::List(_)) {
                Some((1, 2, 3))
            } else if matches!(args[1].bare().node, Node::Atom(_)) && matches!(args[2].bare().node, Node::List(_)) {
                Some((0, 1, 2))
            } else {
                None
            }
        }
        ("rpc.multicall", 5) => Some((1, 2, 3)),
        ("timer.apply_after" | "timer.apply_interval" | "timer.apply_repeatedly", 4) => Some((1, 2, 3)),
        ("timer.tc", 3 | 4) => Some((0, 1, 2)),
        _ => None,
    }
}
