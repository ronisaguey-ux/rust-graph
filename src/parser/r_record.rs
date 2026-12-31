//! What an R program records: one writer for both readers.
//!
//! `src/parser/r.rs` builds an `Expr` from tokens and `src/deep_facts/r.rs`
//! from the CST. R has no statements, only expressions, so an `Expr` is read
//! in one of two ways: for its events, or for the value it hands on.

use std::borrow::Cow;
use std::fmt::Write as _;

use super::fortran::MAX_DEPTH;
use crate::facts::{Facts, Import, IMPORT_STAR};
use crate::json::push_string;

pub(crate) struct Expr {
    node: Node,
    line: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, `TRUE`, `NULL`: names nothing.
    Constant,
    Text(String),
    Name(String),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// `a$b`, `a@b`, `a::b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    Call(Box<Expr>, Vec<Arg>),
    Index(Box<Expr>, Vec<Arg>),
    Pipe(Box<Expr>, Box<Expr>),
    /// The target, then the value.
    Assign(Box<Expr>, Box<Expr>),
    Function(Box<Function>),
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    For(String, Box<Expr>, Box<Expr>),
    /// `while`, or `repeat` when it has no condition.
    While(Option<Box<Expr>>, Box<Expr>),
    Block(Vec<Expr>),
}

pub(crate) struct Arg {
    pub name: Option<String>,
    pub value: Option<Expr>,
}

pub(crate) struct Function {
    pub params: Vec<Arg>,
    pub body: Expr,
    pub end: u32,
}

/// Where the record goes.
pub(crate) trait Sink {
    fn facts(&mut self) -> &mut Facts;
    fn event(&mut self, text: &str);
    fn call(&mut self, path: String, line: u32) -> usize;
    /// Opens a function: what follows is written onto it until `close`.
    fn open(&mut self, name: String, params: Vec<String>, line: u32) {
        self.open_in(name, String::new(), params, line);
    }
    /// Opens a function of the type or the module `owner`.
    fn open_in(&mut self, name: String, owner: String, params: Vec<String>, line: u32);
    /// Opens a type or a module: what follows is written around it, and the
    /// functions in it are its members.
    fn contain(&mut self, name: String, bases: Vec<String>, line: u32) {
        let owner = self.owner();
        self.contain_in(name, owner, bases, line);
    }
    /// Opens a type of the module `owner`.
    fn contain_in(&mut self, name: String, owner: String, bases: Vec<String>, line: u32);
    /// The type or the module whose body is being read.
    fn owner(&self) -> String;
    fn close(&mut self, end: u32);
}

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32) -> Expr {
        let args = |args: &[Arg]| args.iter().filter_map(|arg| arg.value.as_ref()).map(|value| value.height).max().unwrap_or(0);
        let all = |items: &[Expr]| items.iter().map(|item| item.height).max().unwrap_or(0);
        let below = match &node {
            Node::Constant | Node::Text(_) | Node::Name(_) => 0,
            Node::Merge(items) | Node::Block(items) => all(items),
            Node::Member(base, ..) => base.height,
            Node::Call(base, list) | Node::Index(base, list) => base.height.max(args(list)),
            Node::Pipe(left, right) | Node::Assign(left, right) | Node::For(_, left, right) => left.height.max(right.height),
            Node::Function(function) => function.body.height.max(args(&function.params)),
            Node::If(test, then, other) => {
                test.height.max(then.height).max(other.as_ref().map_or(0, |other| other.height))
            }
            Node::While(test, body) => body.height.max(test.as_ref().map_or(0, |test| test.height)),
        };
        if below >= MAX_DEPTH {
            return Expr { node: Node::Constant, line, height: 1 };
        }
        Expr { node, line, height: below + 1 }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn binary(op: &[u8], left: Expr, right: Expr) -> Expr {
        let line = left.line;
        match op {
            b"<-" | b"<<-" | b"=" => Expr::new(Node::Assign(Box::new(left), Box::new(right)), line),
            b"->" | b"->>" => Expr::new(Node::Assign(Box::new(right), Box::new(left)), line),
            b"|>" | b"%>%" => Expr::new(Node::Pipe(Box::new(left), Box::new(right)), line),
            _ => match left.node {
                Node::Merge(mut items) if right.height < MAX_DEPTH => {
                    let height = left.height.max(right.height + 1);
                    items.push(right);
                    Expr { node: Node::Merge(items), line, height }
                }
                node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line),
            },
        }
    }

    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// The parameter a bare name declares.
    pub(crate) fn name(self) -> Option<String> {
        match self.node {
            Node::Name(name) => Some(name),
            _ => None,
        }
    }

    /// Appends `a`, `a$b`, `pkg::a` into `out` without intermediate allocations.
    fn write_path(&self, out: &mut String) -> bool {
        match &self.node {
            Node::Name(name) => {
                out.push_str(name);
                true
            }
            Node::Member(base, field, _) => {
                if !base.write_path(out) {
                    return false;
                }
                out.push('.');
                out.push_str(field);
                true
            }
            _ => false,
        }
    }

    /// `a`, `a$b`, `pkg::a`: the dotted path the other languages write.
    fn path(&self) -> Option<String> {
        match &self.node {
            Node::Name(name) => Some(name.clone()),
            Node::Member(..) => {
                let mut out = String::new();
                self.write_path(&mut out).then_some(out)
            }
            _ => None,
        }
    }

    /// The path of what is called or assigned, where a string is a name too.
    fn named(&self) -> Option<String> {
        match &self.node {
            Node::Text(name) => Some(name.clone()),
            _ => self.path(),
        }
    }

    /// True when evaluating this expression produces no calls or side effects
    /// (so `subscripts` can skip it without allocating/discarding atoms).
    fn is_effect_free(&self) -> bool {
        match &self.node {
            Node::Constant | Node::Text(_) | Node::Name(_) => true,
            Node::Member(base, ..) => base.is_effect_free(),
            _ => false,
        }
    }

    /// The class an instance is made of: `Repo(...)`, `Repo$new(...)`.
    fn class(&self) -> Option<String> {
        let Node::Call(callee, _) = &self.node else { return None };
        let path = match &callee.node {
            Node::Member(class, method, _) if method == "new" => class.path()?,
            _ => callee.path()?,
        };
        let class = path.rsplit('.').next()?;
        class.starts_with(|ch: char| ch.is_ascii_uppercase()).then(|| class.to_string())
    }
}

/// The name a token spells: without the backticks, or the quotes of a string.
pub(crate) fn unquote(text: &[u8]) -> String {
    let inner = match text {
        [b'`' | b'"' | b'\'', inner @ .., _] => inner,
        [b'r' | b'R', b'"' | b'\'', inner @ .., _] => {
            let inner = String::from_utf8_lossy(inner);
            let inner = inner.trim_matches('-');
            return inner.get(1..inner.len().saturating_sub(1)).unwrap_or_default().to_string();
        }
        _ => text,
    };
    String::from_utf8_lossy(inner).into_owned()
}

pub(crate) fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    push_string(&mut out, text);
    out
}

pub(crate) fn atom(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    out.push_str("[\"n\",");
    push_string(&mut out, path);
    out.push(']');
    out
}

/// Finds an argument by keyword name first, falling back to positional index
/// among unnamed arguments.
fn find_arg<'a>(args: &'a [Arg], keyword: &str, pos: usize) -> Option<(usize, &'a Expr)> {
    if let Some((idx, arg)) = args.iter().enumerate().find(|(_, a)| a.name.as_deref() == Some(keyword)) {
        return arg.value.as_ref().map(|v| (idx, v));
    }
    let mut unnamed = 0usize;
    for (idx, arg) in args.iter().enumerate() {
        if arg.name.is_none() {
            if unnamed == pos {
                return arg.value.as_ref().map(|v| (idx, v));
            }
            unnamed += 1;
        }
    }
    None
}

/// Extracts string literals from `"Base"` or `c("Base1", "Base2")`.
fn string_list(expr: &Expr) -> Vec<String> {
    match &expr.node {
        Node::Text(s) if !s.is_empty() => vec![s.clone()],
        Node::Call(callee, args) if callee.named().as_deref() == Some("c") => args
            .iter()
            .filter_map(|a| match a.value.as_ref().map(|v| &v.node) {
                Some(Node::Text(s)) if !s.is_empty() => Some(s.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// Extracts a single owner class name from an S4 `setMethod` signature.
fn signature_owner(expr: &Expr) -> String {
    let usable = |s: &str| !s.is_empty() && !matches!(s, "ANY" | "missing");
    match &expr.node {
        Node::Text(s) if usable(s) => s.clone(),
        Node::Call(callee, args) if matches!(callee.named().as_deref(), Some("c" | "signature")) => {
            let mut found: Option<&str> = None;
            for arg in args {
                if let Some(Expr { node: Node::Text(s), .. }) = &arg.value {
                    if !usable(s) {
                        continue;
                    }
                    if found.is_some() {
                        return String::new();
                    }
                    found = Some(s.as_str());
                }
            }
            found.unwrap_or("").to_string()
        }
        _ => String::new(),
    }
}

pub(crate) struct Writer<'s, 'b, S: Sink> {
    sink: &'s mut S,
    buf: &'b mut String,
}

impl<'s, 'b, S: Sink> Writer<'s, 'b, S> {
    pub(crate) fn new(sink: &'s mut S, buf: &'b mut String) -> Self {
        Self { sink, buf }
    }
    /// Reads an expression for its events.
    pub(crate) fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Block(items) => items.iter().for_each(|item| self.statement(item)),
            Node::If(test, then, other) => self.branch(test, then, other.as_deref(), None),
            Node::For(name, over, body) => {
                self.sink.event("[\"b\"]");
                let over = self.merge(over);
                self.buf.clear();
                let _ = write!(self.buf, "[\"a\",{},[", expr.line);
                push_string(self.buf, name);
                let _ = write!(self.buf, "],{over},0]");
                self.sink.event(self.buf);
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::While(test, body) => {
                if let Some(test) = test {
                    self.plain(test);
                }
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Assign(target, value) => self.assign(target, value, expr.line),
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
            self.sink.event(self.buf);
        }
    }

    fn merge_atoms(mut atoms: Vec<String>) -> Cow<'static, str> {
        match atoms.len() {
            0 => Cow::Borrowed("0"),
            1 => Cow::Owned(atoms.swap_remove(0)),
            _ => {
                let cap = 7 + atoms.iter().map(|a| a.len() + 1).sum::<usize>();
                let mut out = String::with_capacity(cap);
                out.push_str("[\"m\",[");
                for (i, a) in atoms.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(a);
                }
                out.push_str("]]");
                Cow::Owned(out)
            }
        }
    }

    fn merge(&mut self, expr: &Expr) -> Cow<'static, str> {
        let mut atoms = Vec::new();
        self.value(expr, &mut atoms);
        Self::merge_atoms(atoms)
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Text(_) => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Merge(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Member(base, ..) => {
                self.buf.clear();
                if expr.write_path(self.buf) {
                    atoms.push(atom(self.buf));
                } else {
                    self.value(base, atoms);
                }
            }
            // A subscript picks an element and is not the value read; the calls
            // in it still run.
            Node::Index(base, args) => {
                self.value(base, atoms);
                self.subscripts(args, atoms);
            }
            Node::Call(callee, args) => self.called(callee, None, args, atoms),
            Node::Pipe(left, right) => {
                let input = self.merge(left);
                match &right.node {
                    Node::Call(callee, args) => self.called(callee, Some(input), args, atoms),
                    _ if right.path().is_some() => self.called(right, Some(input), &[], atoms),
                    _ => {
                        if input != "0" {
                            atoms.push(input.into_owned());
                        }
                        self.value(right, atoms);
                    }
                }
            }
            Node::Assign(target, value) => {
                self.assign(target, value, expr.line);
                atoms.extend(target.named().map(|path| atom(&path)));
            }
            // A body in braces is a function of its own; one expression belongs
            // to the function around it.
            Node::Function(function) => match function.body.node {
                Node::Block(_) => self.function(format!("<anonymous>@{}", expr.line), function, expr.line),
                _ => {
                    function.params.iter().filter_map(|param| param.value.as_ref()).for_each(|value| self.value(value, atoms));
                    self.value(&function.body, atoms);
                }
            },
            Node::If(test, then, other) => self.branch(test, then, other.as_deref(), Some(atoms)),
            Node::For(..) | Node::While(..) => self.statement(expr),
            Node::Block(items) => {
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
            }
        }
    }

    /// `if`: the values of the arms go to `atoms`, or are events of their arm.
    fn branch(&mut self, test: &Expr, then: &Expr, other: Option<&Expr>, mut atoms: Option<&mut Vec<String>>) {
        self.plain(test);
        self.sink.event("[\"b\"]");
        self.arm(then, atoms.as_deref_mut());
        let mut rest = other;
        while let Some(arm) = rest {
            self.sink.event("[\"e\"]");
            rest = match &arm.node {
                Node::If(test, then, other) => {
                    self.plain(test);
                    self.arm(then, atoms.as_deref_mut());
                    other.as_deref()
                }
                _ => {
                    self.sink.event("[\"f\"]");
                    self.arm(arm, atoms.as_deref_mut());
                    None
                }
            };
        }
        self.sink.event("[\"j\"]");
    }

    fn arm(&mut self, arm: &Expr, atoms: Option<&mut Vec<String>>) {
        match atoms {
            Some(atoms) => self.value(arm, atoms),
            None => self.statement(arm),
        }
    }

    fn subscripts(&mut self, args: &[Arg], atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        for arg in args {
            if let Some(value) = &arg.value {
                if !value.is_effect_free() {
                    self.value(value, &mut inner);
                }
            }
        }
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
    }

    fn function(&mut self, name: String, function: &Function, line: u32) {
        self.function_in(name, String::new(), function, line);
    }

    fn function_in(&mut self, name: String, owner: String, function: &Function, line: u32) {
        let params = function.params.iter().filter_map(|param| param.name.clone()).collect();
        if owner.is_empty() {
            self.sink.open(name, params, line);
        } else {
            self.sink.open_in(name, owner, params, line);
        }
        for param in &function.params {
            // A default is what the parameter holds when nothing is passed.
            if let (Some(name), Some(default)) = (&param.name, &param.value) {
                let value = self.merge(default);
                if value != "0" {
                    self.buf.clear();
                    let _ = write!(self.buf, "[\"a\",{},[", default.line);
                    push_string(self.buf, name);
                    let _ = write!(self.buf, "],{value},1]");
                    self.sink.event(self.buf);
                }
            }
        }
        self.statement(&function.body);
        self.sink.close(function.end);
    }

    /// Emits named methods from a `list(m = function(...) ...)` argument inside
    /// an R6 or Reference Class definition, returning the highest `end_line`.
    fn class_member_list(&mut self, expr: &Expr, owner: &str, mut end: u32) -> u32 {
        let Node::Call(list_callee, list_args) = &expr.node else { return end };
        if list_callee.named().as_deref() != Some("list") {
            return end;
        }
        for member in list_args {
            if let (Some(mname), Some(mval)) = (&member.name, &member.value) {
                if let Node::Function(func) = &mval.node {
                    if !mname.is_empty() {
                        end = end.max(func.end);
                        self.function_in(mname.clone(), owner.to_string(), func, mval.line);
                        continue;
                    }
                }
            }
            if let Some(mval) = &member.value {
                if !mval.is_effect_free() {
                    self.plain(mval);
                }
            }
        }
        end
    }

    /// Handles R6, S4, Reference Class, and `assign` definition calls.
    /// Returns a bitmask of argument indices already handled (so their function
    /// literals are not re-emitted as `<anonymous>@line`).
    fn define_call(&mut self, word: &str, callee: &Expr, args: &[Arg]) -> u64 {
        match word {
            "R6Class" | "R6.R6Class" => {
                let Some((_, Expr { node: Node::Text(class_name), .. })) = find_arg(args, "classname", 0) else {
                    return 0;
                };
                if class_name.is_empty() {
                    return 0;
                }
                let mut bases = Vec::new();
                if let Some((_, inherit)) = find_arg(args, "inherit", 6) {
                    if let Some(path) = inherit.path() {
                        if let Some(base) = path.rsplit('.').next() {
                            if !base.is_empty() {
                                bases.push(base.to_string());
                            }
                        }
                    }
                }
                self.sink.contain(class_name.clone(), bases, callee.line);
                let mut end = callee.line;
                let mut skip = 0u64;
                for (kw, pos) in [("public", 1), ("private", 2), ("active", 3)] {
                    if let Some((idx, expr)) = find_arg(args, kw, pos) {
                        if matches!(&expr.node, Node::Call(c, _) if c.named().as_deref() == Some("list")) {
                            end = self.class_member_list(expr, class_name, end);
                            if idx < 64 {
                                skip |= 1u64 << idx;
                            }
                        }
                    }
                }
                self.sink.close(end);
                skip
            }
            "setClass" | "methods.setClass" => {
                if let Some((_, Expr { node: Node::Text(class_name), .. })) = find_arg(args, "Class", 0) {
                    if !class_name.is_empty() {
                        let bases = find_arg(args, "contains", 4).map_or_else(Vec::new, |(_, e)| string_list(e));
                        self.sink.contain(class_name.clone(), bases, callee.line);
                        self.sink.close(callee.line);
                    }
                }
                0
            }
            "setClassUnion" | "methods.setClassUnion" => {
                if let Some((_, Expr { node: Node::Text(class_name), .. })) = find_arg(args, "name", 0) {
                    if !class_name.is_empty() {
                        let bases = find_arg(args, "members", 1).map_or_else(Vec::new, |(_, e)| string_list(e));
                        self.sink.contain(class_name.clone(), bases, callee.line);
                        self.sink.close(callee.line);
                    }
                }
                0
            }
            "setRefClass" | "methods.setRefClass" => {
                let Some((_, Expr { node: Node::Text(class_name), .. })) = find_arg(args, "Class", 0) else {
                    return 0;
                };
                if class_name.is_empty() {
                    return 0;
                }
                let bases = find_arg(args, "contains", 2).map_or_else(Vec::new, |(_, e)| string_list(e));
                self.sink.contain(class_name.clone(), bases, callee.line);
                let mut end = callee.line;
                let mut skip = 0u64;
                if let Some((idx, expr)) = find_arg(args, "methods", 3) {
                    if matches!(&expr.node, Node::Call(c, _) if c.named().as_deref() == Some("list")) {
                        end = self.class_member_list(expr, class_name, end);
                        if idx < 64 {
                            skip |= 1u64 << idx;
                        }
                    }
                }
                self.sink.close(end);
                skip
            }
            "setMethod" | "methods.setMethod" | "setReplaceMethod" | "methods.setReplaceMethod" => {
                let Some((_, Expr { node: Node::Text(method_name), .. })) = find_arg(args, "f", 0) else {
                    return 0;
                };
                if method_name.is_empty() {
                    return 0;
                }
                let owner = find_arg(args, "signature", 1).map_or_else(String::new, |(_, e)| signature_owner(e));
                let Some((idx, def_expr)) = find_arg(args, "definition", 2) else {
                    return 0;
                };
                if let Node::Function(func) = &def_expr.node {
                    let is_replace = matches!(word, "setReplaceMethod" | "methods.setReplaceMethod");
                    let name = if is_replace && !method_name.ends_with("<-") {
                        format!("{method_name}<-")
                    } else {
                        method_name.clone()
                    };
                    self.function_in(name, owner, func, def_expr.line);
                    if idx < 64 {
                        return 1u64 << idx;
                    }
                }
                0
            }
            "setOldClass" | "methods.setOldClass" => {
                if let Some((_, expr)) = find_arg(args, "Classes", 0) {
                    let list = string_list(expr);
                    if let Some((class_name, bases)) = list.split_first() {
                        self.sink.contain(class_name.clone(), bases.to_vec(), callee.line);
                        self.sink.close(callee.line);
                    }
                }
                0
            }
            "setGeneric" | "methods.setGeneric" | "setGroupGeneric" | "methods.setGroupGeneric" => {
                let Some((_, Expr { node: Node::Text(name), .. })) = find_arg(args, "name", 0) else {
                    return 0;
                };
                if name.is_empty() {
                    return 0;
                }
                if let Some((idx, def_expr)) = find_arg(args, "def", 1) {
                    if let Node::Function(func) = &def_expr.node {
                        self.function_in(name.clone(), String::new(), func, def_expr.line);
                        if idx < 64 {
                            return 1u64 << idx;
                        }
                    }
                }
                0
            }
            "assign" | "base.assign" | "delayedAssign" | "base.delayedAssign" => {
                let Some((_, Expr { node: Node::Text(name), .. })) = find_arg(args, "x", 0) else {
                    return 0;
                };
                if name.is_empty() {
                    return 0;
                }
                if let Some((idx, val_expr)) = find_arg(args, "value", 1) {
                    if let Node::Function(func) = &val_expr.node {
                        self.function_in(name.clone(), String::new(), func, val_expr.line);
                        if idx < 64 {
                            return 1u64 << idx;
                        }
                    }
                }
                0
            }
            _ => 0,
        }
    }

    fn called(&mut self, callee: &Expr, input: Option<Cow<'static, str>>, args: &[Arg], atoms: &mut Vec<String>) {
        let name = callee.named();
        match name.as_deref() {
            Some("return") => {
                let value = args.first().and_then(|arg| arg.value.as_ref()).map(|value| self.merge(value));
                let value = value.or(input).unwrap_or(Cow::Borrowed("0"));
                self.buf.clear();
                let _ = write!(self.buf, "[\"r\",{},{value}]", callee.line);
                return self.sink.event(self.buf);
            }
            Some(
                word @ (
                    "library"
                    | "base.library"
                    | "require"
                    | "base.require"
                    | "source"
                    | "base.source"
                    | "sys.source"
                    | "base.sys.source"
                    | "requireNamespace"
                    | "base.requireNamespace"
                    | "loadNamespace"
                    | "base.loadNamespace"
                    | "attachNamespace"
                    | "base.attachNamespace"
                ),
            ) if self.attached(word, args, callee.line) => return,
            _ => {}
        }
        let skip = name.as_deref().map_or(0, |word| self.define_call(word, callee, args));
        let (path, receiver, line) = match (&callee.node, name) {
            (Node::Member(base, _, line), Some(path)) => {
                self.buf.clear();
                let receiver = if base.write_path(self.buf) {
                    Cow::Owned(atom(self.buf))
                } else {
                    Cow::Borrowed("0")
                };
                (path, receiver, *line)
            }
            (Node::Member(base, field, line), None) => (format!(".{field}"), self.merge(base), *line),
            (_, Some(path)) => (path, Cow::Borrowed("0"), callee.line),
            // `f(x)(y)`: what is called has no name.
            _ => {
                if let Some(input) = input.filter(|input| input != "0") {
                    atoms.push(input.into_owned());
                }
                self.value(callee, atoms);
                return args.iter().filter_map(|arg| arg.value.as_ref()).for_each(|value| self.value(value, atoms));
            }
        };
        let index = self.sink.call(path, line);
        let args = self.arguments_skip(args, input, skip);
        let mut buf = String::with_capacity(receiver.len() + args.iter().map(|a| a.len() + 1).sum::<usize>() + 24);
        let _ = write!(buf, "[\"c\",{index},{receiver},[");
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                buf.push(',');
            }
            buf.push_str(a);
        }
        buf.push_str("]]");
        atoms.push(buf);
    }

    /// The arguments of a call. A piped value is the first one, or stands where
    /// its placeholder does: `.` for `%>%`, `_` for `|>`.
    fn arguments(&mut self, args: &[Arg], input: Option<Cow<'static, str>>) -> Vec<Cow<'static, str>> {
        self.arguments_skip(args, input, 0)
    }

    fn arguments_skip(&mut self, args: &[Arg], mut input: Option<Cow<'static, str>>, skip: u64) -> Vec<Cow<'static, str>> {
        let mut out = Vec::with_capacity(args.len() + usize::from(input.is_some()));
        for (idx, arg) in args.iter().enumerate() {
            let skipped = idx < 64 && (skip & (1u64 << idx)) != 0;
            let placeholder = !skipped && matches!(&arg.value, Some(Expr { node: Node::Name(name), .. }) if name == "." || name == "_");
            let value = if skipped {
                Cow::Borrowed("0")
            } else {
                match (&arg.value, input.take_if(|_| placeholder)) {
                    (_, Some(input)) => input,
                    (Some(value), None) => self.merge(value),
                    (None, None) => Cow::Borrowed("0"),
                }
            };
            out.push(match &arg.name {
                Some(name) => {
                    let mut buf = String::with_capacity(name.len() + value.len() + 12);
                    buf.push_str("[\"k\",");
                    push_string(&mut buf, name);
                    buf.push(',');
                    buf.push_str(&value);
                    buf.push(']');
                    Cow::Owned(buf)
                }
                None => value,
            });
        }
        if let Some(input) = input {
            out.insert(0, input);
        }
        out
    }

    /// `library(dplyr)`, `require("tidyr")`, `requireNamespace("pkg")`,
    /// `loadNamespace("pkg")`, `source("util.R")`: false when the name is computed.
    fn attached(&mut self, word: &str, args: &[Arg], line: u32) -> bool {
        let word = word.strip_prefix("base.").unwrap_or(word);
        if args.iter().any(|arg| arg.name.as_deref() == Some("character.only")) {
            return false;
        }
        let first = args.first().filter(|arg| matches!(arg.name.as_deref(), None | Some("package" | "ns" | "file")));
        let allows_bare_name = matches!(word, "library" | "require");
        let module = match first.and_then(|arg| arg.value.as_ref()).map(|value| &value.node) {
            Some(Node::Text(module)) if !module.is_empty() => module.clone(),
            Some(Node::Name(module)) if allows_bare_name && !module.is_empty() => module.clone(),
            _ => return false,
        };
        let alias = module.clone();
        self.sink.facts().imports.push(Import { line, module, alias, kind: IMPORT_STAR, ..Import::default() });
        true
    }

    fn assign(&mut self, target: &Expr, value: &Expr, line: u32) {
        if let (Node::Function(function), Some(path)) = (&value.node, target.named()) {
            let name = match &target.node {
                Node::Member(_, field, _) => field.clone(),
                _ => path,
            };
            return self.function(name, function, target.line);
        }
        let class = value.class();
        let mut value = self.merge(value);
        let mut calls = Vec::new();
        let mut weak = 0;
        let mut at = target;
        // `names(x)[2] <- "b"` stores into `x`, by way of `names<-`.
        let path = loop {
            if let Some(path) = at.named() {
                break path;
            }
            match &at.node {
                Node::Index(base, args) => {
                    self.subscripts(args, &mut calls);
                    at = base;
                }
                Node::Member(base, ..) => at = base,
                Node::Call(callee, args) => {
                    let first = args.first().and_then(|arg| arg.value.as_ref());
                    let (Some(name), Some(first)) = (callee.named(), first) else { return self.effect(&value, line) };
                    let index = self.sink.call(format!("{name}<-"), callee.line);
                    self.buf.clear();
                    let first_atom = if first.write_path(self.buf) {
                        Cow::Owned(atom(self.buf))
                    } else {
                        Cow::Borrowed("0")
                    };
                    let extra = self.arguments(&args[1..], None);
                    let cap = first_atom.len() + extra.iter().map(|a| a.len() + 1).sum::<usize>() + value.len() + 24;
                    let mut call_buf = String::with_capacity(cap);
                    let _ = write!(call_buf, "[\"c\",{index},0,[{first_atom}");
                    for a in &extra {
                        call_buf.push(',');
                        call_buf.push_str(a);
                    }
                    call_buf.push(',');
                    call_buf.push_str(&value);
                    call_buf.push_str("]]");
                    value = Cow::Owned(call_buf);
                    at = first;
                }
                _ => return self.effect(&value, line),
            }
            weak = 1;
        };
        let calls = Self::merge_atoms(calls);
        self.effect(&calls, line);
        self.buf.clear();
        let _ = write!(self.buf, "[\"a\",{line},[");
        push_string(self.buf, &path);
        let _ = write!(self.buf, "],{value},{weak}]");
        self.sink.event(self.buf);
        if let Some(class) = class.filter(|_| weak == 0) {
            self.sink.facts().vars.push((path, class));
        }
    }
}
