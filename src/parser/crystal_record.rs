//! What a Crystal or a Ruby program records: one writer for both readers.
//!
//! Everything in Crystal is an expression, so a tree is read in one of two
//! ways: for its events, or for the value it hands on. A name alone is a local
//! variable or a call, and which one it is depends on what the method has
//! named before it, as in the parsers of both languages. What only Ruby has is
//! in `ruby_record.rs`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use super::crystal_tree::{declared, definition, head, parameter, Control, Expr, Node, Try};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use super::ruby_record::{built, is_silent, Script};
use crate::facts::{Import, IMPORT_STAR};

pub(crate) struct Writer<'s, S: Sink> {
    pub(super) sink: &'s mut S,
    /// What the method being read has named. Outside of one, and in the code of
    /// a macro, it is not known what a name alone means.
    pub(super) known: Option<HashSet<String>>,
    /// The statements of a macro tag are being read.
    tagged: bool,
    /// What the file declares, when it is Ruby.
    pub(super) script: Option<Script>,
}

/// True for what a statement reads arm by arm instead of as one value.
fn structured(expr: &Expr) -> bool {
    match &expr.node {
        Node::Method(..) | Node::Macro(..) | Node::Type(..) | Node::Require(_) | Node::Tag(..) => true,
        Node::Branch(_) | Node::While(..) | Node::Try(_) | Node::Body(_) | Node::Return(_) | Node::Assign(..) => true,
        Node::Block(_, _, body) => single(body).is_none(),
        _ => false,
    }
}

/// True for `self` and a type: what follows the dot is a method of it.
fn of_type(base: &Expr) -> bool {
    match &base.node {
        Node::Name(name) => name == "self" || base.is_type(),
        Node::Call(callee, _) => callee.is_type(),
        _ => false,
    }
}

/// The one expression a block consists of.
fn single(body: &Expr) -> Option<&Expr> {
    match &body.node {
        Node::Body(items) => items.first().filter(|item| items.len() == 1 && !structured(item)),
        _ => None,
    }
}

/// A setter shares the name of its getter: `def a=(value)`.
fn method_name(name: String) -> String {
    match name.strip_suffix('=') {
        Some(base) if base.ends_with(|last: char| last.is_alphanumeric() || matches!(last, '_' | '}')) => base.to_string(),
        _ => name,
    }
}

/// True for the macros that write accessor methods.
fn accessor(word: &str) -> bool {
    matches!(
        word,
        "getter"
            | "getter?"
            | "getter!"
            | "setter"
            | "property"
            | "property?"
            | "property!"
            | "class_getter"
            | "class_getter?"
            | "class_getter!"
            | "class_setter"
            | "class_property"
            | "class_property?"
            | "class_property!"
    )
}

/// The methods an accessor macro writes for one property, and whether the
/// macro's block is their body.
fn accessor_methods(word: &str, name: &str) -> Vec<(String, bool)> {
    let base = || method_name(name.to_string());
    let query = || format!("{name}?");
    match word {
        "getter" | "class_getter" => vec![(base(), true)],
        "getter?" | "class_getter?" => vec![(query(), true)],
        "getter!" | "class_getter!" => vec![(query(), false), (base(), false)],
        "setter" | "class_setter" => vec![(base(), false)],
        "property" | "class_property" => vec![(base(), true), (base(), false)],
        "property?" | "class_property?" => vec![(query(), true), (base(), false)],
        "property!" | "class_property!" => vec![(query(), false), (base(), false), (base(), false)],
        _ => Vec::new(),
    }
}

/// True for the macros whose block is the body of their getter.
fn accessor_block(word: &str) -> bool {
    matches!(
        word,
        "getter" | "getter?" | "property" | "property?" | "class_getter" | "class_getter?" | "class_property" | "class_property?"
    )
}

/// The name a declaration hands out: `foo`, `:foo`, `foo : T`, `foo = value`.
fn declaration(expr: &Expr) -> Option<(String, Option<&Expr>)> {
    match &expr.node {
        Node::Name(name) | Node::Symbol(name) if !name.is_empty() => Some((name.clone(), None)),
        Node::Typed(inner, _) => declaration(inner).map(|(name, _)| (name, None)),
        Node::Assign(target, value, _) => declaration(target).map(|(name, _)| (name, Some(&**value))),
        _ => None,
    }
}

/// The name of a property a macro writes, without a type or default.
fn declared_name(expr: &Expr) -> Option<String> {
    declaration(expr).map(|(name, _)| name)
}

fn merge_atoms(mut atoms: Vec<String>) -> String {
    match atoms.len() {
        0 => "0".to_string(),
        1 => atoms.pop().unwrap(),
        2 => {
            if atoms[0] == atoms[1] {
                atoms.pop().unwrap()
            } else {
                format!("[\"m\",[{}]]", atoms.join(","))
            }
        }
        _ => merged(atoms),
    }
}

/// True for each tag whose partners stand in the same list: together they make
/// a branch. A tag may also close what another list has opened.
fn paired(items: &[Expr]) -> Vec<bool> {
    let (mut paired, mut open) = (vec![false; items.len()], Vec::<Vec<usize>>::new());
    for (at, item) in items.iter().enumerate() {
        match item.node {
            Node::Tag(Control::Open, _) => open.push(vec![at]),
            Node::Tag(Control::Middle | Control::Else, _) => open.iter_mut().last().into_iter().for_each(|tags| tags.push(at)),
            Node::Tag(Control::End, _) => {
                for tag in open.pop().into_iter().flatten().chain([at]) {
                    paired[tag] = true;
                }
            }
            _ => {}
        }
    }
    paired
}

/// The modules the body of a type mixes in: their methods are its own.
fn included(body: &Expr, ruby: bool) -> Vec<String> {
    let Node::Body(items) = &body.node else { return Vec::new() };
    let mut out = Vec::new();
    for item in items {
        let Node::Call(callee, args) = &item.node else { continue };
        let path = callee.path();
        if ruby {
            if matches!(path.as_deref(), Some("include" | "prepend" | "extend")) {
                // `extend self` makes a module's own methods its module methods;
                // it mixes no other module in.
                out.extend(args.iter().filter_map(head).filter(|module| module != "self"));
            }
        } else if matches!(path.as_deref(), Some("include" | "extend")) {
            out.extend(args.first().and_then(head).filter(|module| module != "self"));
        }
    }
    out
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn new(sink: &'s mut S) -> Self {
        Writer { sink, known: None, tagged: false, script: None }
    }

    /// Reads a Crystal program, recording unambiguous variable/field types
    /// from constructor assignments and type restrictions before walking.
    pub(crate) fn crystal(sink: &'s mut S, program: &Expr) {
        sink.facts().vars.extend(crystal_typed(program));
        Writer::new(sink).statement(program);
    }

    /// A Ruby program has no macros, so what a name means is known everywhere.
    pub(crate) fn of_ruby(sink: &'s mut S, program: &Expr) -> Self {
        Writer { sink, known: Some(HashSet::new()), tagged: false, script: Some(Script::of(program)) }
    }

    /// Reads an expression for its events.
    pub(crate) fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Body(items) => self.items(items),
            Node::Branch(arms) => self.branch(arms, None),
            Node::Try(parts) => self.attempt(parts, None),
            Node::Block(call, params, body) => {
                if self.writes_method(expr) {
                    return;
                }
                if self.crystal_declaration(expr, call, Some(body)) {
                    return;
                }
                if single(body).is_none() {
                    self.statement(call);
                    self.block(call, params, body);
                } else {
                    self.plain(expr);
                }
            }
            Node::Call(..) => {
                if !self.crystal_declaration(expr, expr, None) {
                    self.plain(expr);
                }
            }
            Node::While(test, body) => {
                self.plain(test);
                self.sink.event("[\"b\"]");
                self.statement(body);
                self.sink.event("[\"j\"]");
            }
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Method(signature, body) => self.method(expr, signature, body),
            Node::Macro(signature, body) => {
                if let Some(defined) = definition(signature) {
                    let owner = self.sink.owner();
                    self.define((defined.name, owner), defined.params, body, (expr.line, expr.end), None);
                }
            }
            Node::Type(of, body) => self.contain(expr, of, body),
            Node::Tag(control, items) => self.tag(*control, items),
            // `x : T` and `Red` only declare.
            Node::Typed(inner, _) => self.learn(inner),
            Node::Name(name) if self.tagged && !expr.is_type() => {
                let index = self.sink.call(name.clone(), expr.line);
                self.effect(&format!("[\"c\",{index},0,[]]"), expr.line);
            }
            Node::Name(_) if expr.is_type() => {}
            Node::Require(module) => {
                let (module, alias) = (module.clone(), module.rsplit('/').next().unwrap_or(module).to_string());
                let import = Import { line: expr.line, module, alias, kind: IMPORT_STAR, ..Import::default() };
                self.sink.facts().imports.push(import);
            }
            _ => self.plain(expr),
        }
    }

    /// Statements, and the macro tags that choose among them.
    fn items(&mut self, items: &[Expr]) {
        if self.script.is_some() || !items.iter().any(|item| matches!(item.node, Node::Tag(..))) {
            for item in items {
                self.statement(item);
            }
            return;
        }
        for (item, paired) in items.iter().zip(paired(items)) {
            self.statement(item);
            match item.node {
                Node::Tag(Control::Open, _) if paired => self.sink.event("[\"b\"]"),
                Node::Tag(Control::Middle, _) if paired => self.sink.event("[\"e\"]"),
                Node::Tag(Control::Else, _) if paired => {
                    self.sink.event("[\"e\"]");
                    self.sink.event("[\"f\"]");
                }
                Node::Tag(Control::End, _) if paired => self.sink.event("[\"j\"]"),
                _ => {}
            }
        }
    }

    /// Code the compiler runs: its names are not those of the method around it.
    fn macros(&mut self, tagged: bool, read: impl FnOnce(&mut Self)) {
        let known = self.known.take();
        let before = std::mem::replace(&mut self.tagged, tagged);
        read(self);
        (self.known, self.tagged) = (known, before);
    }

    /// `{% skip_file %}` calls a method; `{% if name %}` only reads a name.
    fn tag(&mut self, control: Control, items: &[Expr]) {
        self.macros(control == Control::Nothing, |writer| items.iter().for_each(|item| writer.statement(item)));
    }

    /// `{ |a| ... }` or `do |a| ... end` of more than one expression. What it is
    /// handed comes from what the method is called on.
    fn block(&mut self, call: &Expr, params: &[Expr], body: &Expr) {
        self.sink.event("[\"b\"]");
        self.given(call, params);
        self.statement(body);
        self.sink.event("[\"j\"]");
    }

    fn given(&mut self, call: &Expr, params: &[Expr]) {
        let mut names = Vec::new();
        params.iter().for_each(|param| parameter(param, &mut names));
        params.iter().for_each(|param| self.learn(param));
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

    fn learn(&mut self, target: &Expr) {
        if let Some(known) = &mut self.known {
            let mut names = Vec::new();
            declared(target, &mut names);
            known.extend(names);
        }
    }

    fn contain(&mut self, expr: &Expr, of: &Expr, body: &Expr) {
        let (name, sides) = match &of.node {
            Node::Merge(sides) => (head(&sides[0]), &sides[1..]),
            _ => (head(of), &[][..]),
        };
        let built = sides.first().filter(|_| self.script.is_some()).and_then(built);
        let mut bases = built.as_ref().map_or_else(|| sides.iter().filter_map(head).collect(), |built| built.bases.clone());
        for mixin in included(body, self.script.is_some()) {
            if !bases.contains(&mixin) {
                bases.push(mixin);
            }
        }
        let named = name.map(|name| self.sink.contain_in(name, String::new(), bases, expr.line)).is_some();
        let known = self.known.as_ref().map(|_| HashSet::new());
        let known = std::mem::replace(&mut self.known, known);
        built.into_iter().for_each(|built| self.members(&built.members, expr.line));
        self.statement(body);
        self.known = known;
        if named {
            self.sink.close(expr.end);
        }
    }

    /// `getter`, `property`, `record`, `delegate`: what they declare, not calls.
    fn crystal_declaration(&mut self, expr: &Expr, call: &Expr, block: Option<&Expr>) -> bool {
        if self.script.is_some() {
            return false;
        }
        let Node::Call(callee, args) = &call.node else { return false };
        let Node::Name(word) = &callee.node else { return false };
        match word.as_str() {
            "record" => self.crystal_record(expr, args, block),
            "delegate" if block.is_none() => self.crystal_delegate(expr, args),
            _ if accessor(word) => self.crystal_accessor(expr, word, args, block),
            _ => false,
        }
    }

    fn crystal_accessor(&mut self, expr: &Expr, word: &str, args: &[Expr], block: Option<&Expr>) -> bool {
        let owner = self.sink.owner();
        let arg_block = args.iter().find_map(|arg| match &arg.node {
            Node::Block(call, _, body) if declaration(call).is_some() => Some(&**body),
            _ => None,
        });
        let block = block.or(arg_block);
        if owner.is_empty() || (block.is_some() && !accessor_block(word)) {
            return false;
        }
        let mut seen = HashSet::new();
        let mut methods = Vec::new();
        for arg in args {
            let inner = match &arg.node {
                Node::Block(call, _, _) => &**call,
                _ => arg,
            };
            let Some((name, value)) = declaration(inner) else { continue };
            if let Some(value) = value {
                self.plain(value);
            }
            for (method, body) in accessor_methods(word, &name) {
                if seen.insert(method.clone()) {
                    methods.push((method, body));
                }
            }
        }
        if methods.is_empty() {
            return false;
        }
        for (name, body) in methods {
            if let (Some(body), true) = (block, body) {
                self.define((name, owner.clone()), &[], body, (expr.line, expr.end), Some(HashSet::new()));
            } else {
                self.sink.open_in(name, owner.clone(), Vec::new(), expr.line);
                self.sink.close(expr.line);
            }
        }
        true
    }

    fn crystal_record(&mut self, expr: &Expr, args: &[Expr], block: Option<&Expr>) -> bool {
        let Some(name) = args.first().and_then(head).filter(|name| name.starts_with(|first: char| first.is_ascii_uppercase())) else {
            return false;
        };
        let known = self.known.as_ref().map(|_| HashSet::new());
        let known = std::mem::replace(&mut self.known, known);
        let bases = block.map_or_else(Vec::new, |body| included(body, false));
        self.sink.contain_in(name.clone(), String::new(), bases, expr.line);
        let mut seen = HashSet::new();
        for arg in &args[1..] {
            let Some((field, value)) = declaration(arg) else { continue };
            if let Some(value) = value {
                self.plain(value);
            }
            let field = method_name(field);
            if seen.insert(field.clone()) {
                self.sink.open_in(field, name.clone(), Vec::new(), arg.line);
                self.sink.close(arg.line);
            }
        }
        if let Some(body) = block {
            self.statement(body);
        }
        self.known = known;
        self.sink.close(expr.end);
        true
    }

    fn crystal_delegate(&mut self, expr: &Expr, args: &[Expr]) -> bool {
        let owner = self.sink.owner();
        if owner.is_empty() {
            return false;
        }
        let mut seen = HashSet::new();
        let mut names = Vec::new();
        for arg in args {
            if matches!(&arg.node, Node::Label(name, _) if name == "to") {
                break;
            }
            let Some(name) = declared_name(arg) else { continue };
            let name = method_name(name);
            if seen.insert(name.clone()) {
                names.push(name);
            }
        }
        if names.is_empty() {
            return false;
        }
        for name in names {
            self.sink.open_in(name, owner.clone(), Vec::new(), expr.line);
            self.sink.close(expr.line);
        }
        true
    }

    fn plain(&mut self, expr: &Expr) {
        if matches!(expr.node, Node::Constant | Node::Text(_) | Node::Symbol(_)) {
            return;
        }
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    pub(super) fn effect(&mut self, value: &str, line: u32) {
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

    pub(super) fn merge(&mut self, expr: &Expr) -> String {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Symbol(_) => return "0".to_string(),
            Node::Name(name) if matches!(name.as_str(), "_" | "yield") => return "0".to_string(),
            Node::Name(name) if self.script.is_some() && is_silent(name) => return "0".to_string(),
            Node::Name(name) if !self.calls(expr) => return atom(name),
            _ => {}
        }
        let mut atoms = Vec::with_capacity(1);
        self.value(expr, &mut atoms);
        merge_atoms(atoms)
    }

    fn merge_into(&mut self, expr: &Expr, out: &mut String) {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Symbol(_) => out.push('0'),
            Node::Name(name) if matches!(name.as_str(), "_" | "yield") => out.push('0'),
            Node::Name(name) if self.script.is_some() && is_silent(name) => out.push('0'),
            Node::Name(name) if !self.calls(expr) => out.push_str(&atom(name)),
            _ => {
                let mut atoms = Vec::with_capacity(1);
                self.value(expr, &mut atoms);
                match atoms.len() {
                    0 => out.push('0'),
                    1 => out.push_str(&atoms[0]),
                    2 if atoms[0] == atoms[1] => out.push_str(&atoms[0]),
                    2 => {
                        out.push_str("[\"m\",[");
                        out.push_str(&atoms[0]);
                        out.push(',');
                        out.push_str(&atoms[1]);
                        out.push_str("]]");
                    }
                    _ => out.push_str(&merged(atoms)),
                }
            }
        }
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Constant | Node::Text(_) | Node::Symbol(_) => {}
            Node::Refer(name) => self.refer(name, expr.line, atoms),
            Node::Name(name) if matches!(name.as_str(), "_" | "yield") => {}
            Node::Name(name) if self.script.is_some() && is_silent(name) => {}
            Node::Name(name) if self.calls(expr) => {
                let index = self.sink.call(name.clone(), expr.line);
                atoms.push(format!("[\"c\",{index},0,[]]"));
            }
            Node::Name(name) => atoms.push(atom(name)),
            Node::Field(name) => atoms.push(atom(&format!("self.{name}"))),
            Node::Written(_, items) => {
                self.macros(false, |writer| items.iter().for_each(|item| writer.value(item, atoms)));
            }
            Node::Merge(items) | Node::Sequence(items) | Node::Choice(items) => {
                items.iter().for_each(|item| self.value(item, atoms));
            }
            Node::Body(items) => {
                if let Some((last, before)) = items.split_last() {
                    self.items(before);
                    self.value(last, atoms);
                }
            }
            Node::Member(base, name, _) => match expr.path() {
                // Ruby has no fields: what follows a dot is a method.
                Some(path)
                    if self.script.is_none() && !self.calls(expr) && !name.ends_with(['?', '!']) && !of_type(base) =>
                {
                    atoms.push(atom(&path));
                }
                _ => self.called(expr, &[], None, atoms),
            },
            Node::Call(callee, args) => self.called(callee, args, None, atoms),
            Node::Label(_, value) => self.value(value, atoms),
            Node::Block(..) if self.writes_method(expr) => {}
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
            Node::Typed(inner, _) => {
                self.learn(inner);
                self.value(inner, atoms);
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr, target, value, *reads);
                let mut names = Vec::new();
                declared(target, &mut names);
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            // A body of statements is a function of its own; one expression
            // belongs to the method around it.
            Node::Proc(params, body) => {
                params.iter().for_each(|param| self.learn(param));
                match single(body) {
                    Some(result) => self.value(result, atoms),
                    None => {
                        let name = (format!("<anonymous>@{}", expr.line), String::new());
                        let known = self.known.clone();
                        self.define(name, params, body, (expr.line, expr.end), known);
                    }
                }
            }
            Node::Branch(arms) => self.branch(arms, Some(atoms)),
            Node::Try(parts) => self.attempt(parts, Some(atoms)),
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                self.sink.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            _ => self.statement(expr),
        }
    }

    /// True when a path starts with a call: the method has no such variable.
    fn calls(&self, expr: &Expr) -> bool {
        let named = |name: &str| name.starts_with(|first: char| first.is_lowercase() || first == '_') && name != "self";
        match (&self.known, expr.root()) {
            // The parameter of a block that names none.
            (_, Some("it" | "_1" | "_2")) if self.script.is_some() => false,
            (Some(known), Some(root)) => named(root) && !root.starts_with("__") && !known.contains(root),
            _ => false,
        }
    }

    pub(super) fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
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
                self.known.iter_mut().for_each(|known| {
                    known.insert(name.clone());
                });
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            self.arm(handler, atoms.as_deref_mut());
        }
        if let Some(other) = &parts.other {
            self.sink.event("[\"e\"]");
            self.sink.event("[\"f\"]");
            self.arm(other, atoms);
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

    fn method(&mut self, expr: &Expr, signature: &Expr, body: &Expr) {
        let Some(defined) = definition(signature).filter(|defined| !defined.name.is_empty()) else {
            return self.statement(body);
        };
        let owner = defined.owner.unwrap_or_else(|| self.sink.owner());
        if self.script.is_some() {
            self.exposes(&owner, &defined.name, expr.line);
            return self.define((defined.name, owner), defined.params, body, (expr.line, expr.end), Some(HashSet::new()));
        }
        self.define((method_name(defined.name), owner), defined.params, body, (expr.line, expr.end), Some(HashSet::new()));
    }

    pub(super) fn define(
        &mut self,
        (name, owner): (String, String),
        params: &[Expr],
        body: &Expr,
        span: (u32, u32),
        known: Option<HashSet<String>>,
    ) {
        let mut names = Vec::new();
        params.iter().for_each(|param| parameter(param, &mut names));
        self.sink.open_in(name, owner, names, span.0);
        let before = std::mem::replace(&mut self.known, known);
        for param in params {
            self.learn(param);
            self.param(param);
        }
        self.statement(body);
        self.known = before;
        self.sink.close(span.1);
    }

    /// What a parameter does before the body: it holds a value when nothing is
    /// passed, and `@name` stores what is.
    fn param(&mut self, param: &Expr) {
        match &param.node {
            Node::Assign(param, value, _) => {
                let value = self.merge(value);
                if value != "0" {
                    let mut names = Vec::new();
                    declared(param, &mut names);
                    self.bind(&names, &value, param.line, true);
                }
                self.param(param);
            }
            Node::Field(name) => self.bind(&[format!("self.{name}")], &atom(name), param.line, false),
            Node::Label(name, value) if !matches!(&value.node, Node::Name(same) if same == name) => {
                let value = self.merge(value);
                if value != "0" {
                    self.bind(std::slice::from_ref(name), &value, param.line, true);
                }
            }
            Node::Typed(inner, _) => self.param(inner),
            Node::Call(_, args) => args.iter().for_each(|arg| self.param(arg)),
            Node::Tag(control, items) => self.tag(*control, items),
            Node::Written(..) => {
                let mut calls = Vec::new();
                self.calls_in(param, &mut calls);
                self.effect(&merge_atoms(calls), param.line);
            }
            _ => {}
        }
    }

    /// `callee(args)`, with what its block results in as the last argument.
    fn called(&mut self, callee: &Expr, args: &[Expr], result: Option<&Expr>, atoms: &mut Vec<String>) {
        let (path, receiver, line) = match &callee.node {
            // `Array(Int32)` is a type.
            _ if callee.is_type() && self.script.is_none() => return atoms.extend(callee.path().as_deref().map(atom)),
            Node::Name(name) if name == "yield" => {
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
            Node::Name(name) if self.script.is_some() && is_silent(name) => {
                args.iter().for_each(|arg| self.value(arg, atoms));
                return;
            }
            Node::Name(_) if self.imports(callee, args) => return,
            Node::Name(name) => (self.on_self(name).unwrap_or_else(|| name.clone()), Cow::Borrowed("0"), callee.line),
            Node::Member(base, name, line) => match callee.path() {
                Some(path) => (path, Cow::Owned(self.merge(base)), *line),
                None => (format!(".{name}"), Cow::Owned(self.merge(base)), *line),
            },
            // `{{name}}(a)`, `f(x)(y)`: what is called has no name to follow.
            _ => {
                self.value(callee, atoms);
                args.iter().chain(result).for_each(|arg| self.value(arg, atoms));
                return;
            }
        };
        let index = self.sink.call(path, line);
        let mut out = String::with_capacity(24 + args.len() * 8);
        let _ = write!(out, "[\"c\",{index},{receiver},[");
        let mut first = true;
        for arg in args {
            match &arg.node {
                Node::Tag(..) => self.statement(arg),
                Node::Label(name, value) => {
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    out.push_str("[\"k\",");
                    out.push_str(&quoted(name));
                    out.push(',');
                    self.merge_into(value, &mut out);
                    out.push(']');
                }
                _ => {
                    if !first {
                        out.push(',');
                    }
                    first = false;
                    self.merge_into(arg, &mut out);
                }
            }
        }
        if let Some(result) = result {
            if !first {
                out.push(',');
            }
            self.merge_into(result, &mut out);
        }
        out.push_str("]]");
        atoms.push(out);
        if self.script.is_some() {
            self.meant(callee, args, line, atoms);
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        if self.script.is_some() {
            if self.builds(expr, target, value) {
                return;
            }
            self.sets(target);
        }
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merge_atoms(calls), expr.line);
        self.learn(target);
        self.bind(&names, &value, expr.line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match (&target.node, target.path()) {
            (_, Some(path)) => names.extend((path != "_").then_some(path)),
            (Node::Sequence(items) | Node::Merge(items) | Node::Body(items), _) => {
                items.iter().for_each(|item| self.targets(item, names, calls, weak));
            }
            (Node::Typed(inner, _), _) => self.targets(inner, names, calls, weak),
            (Node::Written(name, _), _) => names.push(name.clone()),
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

/// The unambiguous class of each Crystal variable or instance variable from
/// `x = Foo.new`, `x : Foo`, `@x : Foo`, `def f(x : Foo)`, or `getter x : Foo`.
fn crystal_typed(program: &Expr) -> Vec<(String, String)> {
    fn record(found: &mut HashMap<String, Option<String>>, path: String, class: Option<String>) {
        if path.is_empty() || path == "_" {
            return;
        }
        found
            .entry(path)
            .and_modify(|known| *known = known.take().filter(|known| Some(known) == class.as_ref()))
            .or_insert(class);
    }

    fn var_path(expr: &Expr) -> Option<String> {
        match &expr.node {
            Node::Name(name) if !expr.is_type() && name != "_" => Some(name.clone()),
            Node::Field(name) => Some(format!("self.{name}")),
            Node::Typed(inner, _) => var_path(inner),
            _ => None,
        }
    }

    fn see(expr: &Expr, found: &mut HashMap<String, Option<String>>) {
        match &expr.node {
            Node::Method(signature, body) => {
                if let Some(defined) = definition(signature) {
                    for param in defined.params {
                        see(param, found);
                    }
                }
                see(body, found);
                return;
            }
            Node::Call(callee, args) => {
                if let Node::Name(word) = &callee.node {
                    if accessor(word) {
                        for arg in args {
                            let inner = match &arg.node {
                                Node::Block(call, _, _) => &**call,
                                _ => arg,
                            };
                            let target = match &inner.node {
                                Node::Assign(lhs, _, _) => &**lhs,
                                _ => inner,
                            };
                            if let Node::Typed(lhs, Some(ty)) = &target.node {
                                if let Some((name, _)) = declaration(lhs) {
                                    record(found, format!("self.{name}"), Some(ty.clone()));
                                }
                            }
                        }
                    }
                }
            }
            Node::Typed(inner, Some(ty)) => {
                if let Some(path) = var_path(inner) {
                    record(found, path, Some(ty.clone()));
                }
            }
            Node::Assign(target, value, _) => {
                let made = match &value.node {
                    Node::Call(callee, _) => &**callee,
                    _ => &**value,
                };
                let class = match &made.node {
                    Node::Member(base, name, _) if name == "new" && base.is_type() => head(base),
                    _ => None,
                };
                if let Some(path) = target.path().filter(|_| !target.is_type()) {
                    if class.is_some() || !matches!(&target.node, Node::Typed(_, Some(_))) {
                        record(found, path, class);
                    }
                }
            }
            _ => {}
        }
        expr.node.each(&mut |inner| see(inner, found));
    }

    let mut found = HashMap::new();
    see(program, &mut found);
    let mut out: Vec<(String, String)> = found.into_iter().filter_map(|(path, class)| Some((path, class?))).collect();
    out.sort_unstable();
    out
}
