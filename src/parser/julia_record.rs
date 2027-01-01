//! What a Julia program records: one writer for both readers.
//!
//! Everything in Julia is an expression, so a tree is read in one of two ways:
//! for its events, or for the value it hands on.

use std::collections::HashSet;
use std::fmt::Write as _;

use super::julia_tree::{declared, definition, head, signature, Definition, Expr, Node, Path, Try};
use super::r_record::{atom, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR};
use crate::json::push_string;

/// Deduplicate and wrap `atoms` without allocating a `HashSet` for small lists.
fn merged(mut atoms: Vec<String>) -> String {
    match atoms.len() {
        0 => "0".to_string(),
        1 => atoms.swap_remove(0),
        n if n <= 16 => {
            let mut kept: Vec<&str> = Vec::with_capacity(n);
            let mut total = 7usize;
            for a in &atoms {
                let s = a.as_str();
                if !kept.contains(&s) {
                    kept.push(s);
                    total += s.len() + 1;
                }
            }
            if kept.len() == 1 {
                return atoms.swap_remove(0);
            }
            let mut out = String::with_capacity(total);
            out.push_str("[\"m\",[");
            for (i, s) in kept.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(s);
            }
            out.push_str("]]");
            out
        }
        n => {
            let mut seen = HashSet::with_capacity(n);
            let mut kept: Vec<&str> = Vec::with_capacity(n);
            let mut total = 7usize;
            for a in &atoms {
                let s = a.as_str();
                if seen.insert(s) {
                    kept.push(s);
                    total += s.len() + 1;
                }
            }
            if kept.len() == 1 {
                return atoms.swap_remove(0);
            }
            let mut out = String::with_capacity(total);
            out.push_str("[\"m\",[");
            for (i, s) in kept.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(s);
            }
            out.push_str("]]");
            out
        }
    }
}

fn call_json(index: usize, receiver: &str, args: &[String]) -> String {
    let args_len: usize = args.iter().map(|a| a.len() + 1).sum();
    let mut out = String::with_capacity(16 + receiver.len() + args_len);
    let _ = write!(out, "[\"c\",{index},{receiver},[");
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(arg);
    }
    out.push_str("]]");
    out
}

pub(crate) struct Writer<'s, S: Sink>(pub &'s mut S);

/// True for what a statement reads arm by arm instead of as one value.
fn structured(expr: &Expr) -> bool {
    match &expr.node {
        Node::Macro(_, args) => args.iter().any(structured),
        Node::Function(..) | Node::MacroDefinition(..) | Node::Type(..) | Node::Module(..) | Node::Import(_) => true,
        Node::If(..) | Node::For(..) | Node::While(..) | Node::Try(_) | Node::Block(_) | Node::Do(..) => true,
        Node::Assign(..) | Node::Return(_) | Node::Declare(_) => true,
        _ => false,
    }
}

impl<S: Sink> Writer<'_, S> {
    /// Reads an expression for its events.
    pub(crate) fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Block(items) => items.iter().for_each(|item| self.statement(item)),
            Node::If(test, then, other) => self.branch(test, then, other.as_deref(), None),
            Node::Try(parts) => self.attempt(parts, None),
            Node::Macro(name, args) if args.iter().any(structured) => {
                let index = self.0.call(name.clone(), expr.line);
                let mut buf = String::with_capacity(32 + args.len() * 8);
                let _ = write!(buf, "[\"x\",{},[\"c\",{index},0,[", expr.line);
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        buf.push(',');
                    }
                    if structured(arg) {
                        buf.push('0');
                    } else {
                        buf.push_str(&self.merge(arg));
                    }
                }
                buf.push_str("]]]");
                self.0.event(&buf);
                args.iter().filter(|arg| structured(arg)).for_each(|arg| self.statement(arg));
            }
            Node::Do(call, body) => {
                self.statement(call);
                self.block(body);
            }
            Node::For(over, body) => {
                self.0.event("[\"b\"]");
                for (target, over) in over {
                    let mut names = Vec::new();
                    declared(target, &mut names);
                    let value = self.merge(over);
                    self.bind(&names, &value, target.line, false);
                }
                self.statement(body);
                self.0.event("[\"j\"]");
            }
            Node::While(test, body) => {
                self.plain(test);
                self.block(body);
            }
            Node::Assign(target, value, reads) => self.assign(expr, target, value, *reads),
            Node::Function(head, body) => self.function(expr, head, body),
            Node::MacroDefinition(head, body) => {
                let (callee, params) = match &signature(head).node {
                    Node::Call(callee, params) => (&**callee, &params[..]),
                    // `macro cmd end` only declares the name.
                    _ => (&**head, &[][..]),
                };
                if let Some(name) = callee.name() {
                    let owner = self.0.owner();
                    self.define(format!("@{name}"), owner, None, params, body, (expr.line, expr.end));
                }
            }
            Node::Type(of, body) => {
                let (of, bases) = match &of.node {
                    Node::Merge(sides) => (&sides[0], sides[1..].iter().filter_map(head).collect()),
                    _ => (&**of, Vec::new()),
                };
                self.contain(expr, head(of), bases, |writer| writer.field(body));
            }
            Node::Module(name, body) => self.contain(expr, head(name), Vec::new(), |writer| writer.statement(body)),
            Node::Import(paths) => self.import(paths, expr.line),
            // `global x` reads nothing.
            Node::Declare(inner) => {
                if structured(inner) {
                    self.statement(inner);
                }
            }
            _ => self.plain(expr),
        }
    }

    fn block(&mut self, body: &Expr) {
        self.0.event("[\"b\"]");
        self.statement(body);
        self.0.event("[\"j\"]");
    }

    /// The body of a type: its fields are names it declares and reads nothing
    /// of, and its constructors are functions.
    fn field(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Block(items) => items.iter().for_each(|item| self.field(item)),
            Node::Macro(_, args) => args.iter().for_each(|arg| self.field(arg)),
            Node::Declare(inner) => self.field(inner),
            Node::Name(_) | Node::Typed(..) => {}
            _ => self.statement(expr),
        }
    }

    fn contain(&mut self, expr: &Expr, name: Option<String>, bases: Vec<String>, body: impl FnOnce(&mut Self)) {
        let named = name.map(|name| self.0.contain(name, bases, expr.line)).is_some();
        body(self);
        if named {
            self.0.close(expr.end);
        }
    }

    fn plain(&mut self, expr: &Expr) {
        let value = self.merge(expr);
        self.effect(&value, expr.line);
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            let mut buf = String::with_capacity(14 + value.len());
            let _ = write!(buf, "[\"x\",{line},{value}]");
            self.0.event(&buf);
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        let names_len: usize = names.iter().map(|n| n.len() + 3).sum();
        let mut buf = String::with_capacity(20 + names_len + value.len());
        let _ = write!(buf, "[\"a\",{line},[");
        for (i, name) in names.iter().enumerate() {
            if i > 0 {
                buf.push(',');
            }
            push_string(&mut buf, name);
        }
        let _ = write!(buf, "],{value},{}]", u8::from(weak));
        self.0.event(&buf);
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
            Node::Constant | Node::Text(_) | Node::Operator(_) => {}
            Node::Name(name) => atoms.push(atom(name)),
            Node::Merge(items) | Node::Tuple(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::Interpolated(inner) | Node::Where(inner) => self.value(inner, atoms),
            Node::Member(base, ..) => match expr.path() {
                Some(path) => atoms.push(atom(&path)),
                None => self.value(base, atoms),
            },
            // A subscript picks an element and a type only describes one, so
            // neither is the value read; the calls in them still run.
            Node::Index(base, inner) | Node::Curly(base, inner) => {
                self.value(base, atoms);
                inner.iter().for_each(|inner| self.calls_in(inner, atoms));
            }
            Node::Typed(base, of) => {
                base.iter().for_each(|base| self.value(base, atoms));
                self.calls_in(of, atoms);
            }
            Node::Call(callee, args) => self.called(callee, None, args, atoms),
            Node::Macro(name, args) => {
                let index = self.0.call(name.clone(), expr.line);
                let args = self.arguments(args, None);
                atoms.push(call_json(index, "0", &args));
            }
            Node::Pipe(left, right) => {
                let input = self.merge(left);
                match right.path() {
                    Some(_) => self.called(right, Some(input), &[], atoms),
                    None => {
                        atoms.extend((input != "0").then_some(input));
                        self.value(right, atoms);
                    }
                }
            }
            Node::Assign(target, value, reads) => {
                self.assign(expr, target, value, *reads);
                let mut names = Vec::new();
                declared(target, &mut names);
                atoms.extend(names.iter().map(|name| atom(name)));
            }
            // A body in a block is a function of its own; one expression
            // belongs to the function around it.
            Node::Lambda(params, body) => match body.node {
                Node::Block(_) => self.lambda(None, params, body, (expr.line, expr.end)),
                _ => self.value(body, atoms),
            },
            Node::Do(call, body) => {
                self.value(call, atoms);
                self.block(body);
            }
            Node::If(test, then, other) => self.branch(test, then, other.as_deref(), Some(atoms)),
            Node::Try(parts) => self.attempt(parts, Some(atoms)),
            Node::Block(items) => {
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
            }
            Node::Return(value) => {
                let value = value.as_ref().map_or_else(|| "0".to_string(), |value| self.merge(value));
                let mut buf = String::with_capacity(14 + value.len());
                let _ = write!(buf, "[\"r\",{},{value}]", expr.line);
                self.0.event(&buf);
            }
            Node::Declare(inner) => self.value(inner, atoms),
            _ => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let start = atoms.len();
        self.value(expr, atoms);
        let mut write = start;
        for read in start..atoms.len() {
            if atoms[read].starts_with("[\"c\"") {
                if write != read {
                    atoms.swap(write, read);
                }
                write += 1;
            }
        }
        atoms.truncate(write);
    }

    /// `if`: the values of the arms go to `atoms`, or are events of their arm.
    fn branch(&mut self, test: &Expr, then: &Expr, other: Option<&Expr>, mut atoms: Option<&mut Vec<String>>) {
        self.plain(test);
        self.0.event("[\"b\"]");
        self.arm(then, atoms.as_deref_mut());
        let mut rest = other;
        while let Some(arm) = rest {
            self.0.event("[\"e\"]");
            rest = match &arm.node {
                Node::If(test, then, other) => {
                    self.plain(test);
                    self.arm(then, atoms.as_deref_mut());
                    other.as_deref()
                }
                _ => {
                    self.0.event("[\"f\"]");
                    self.arm(arm, atoms.as_deref_mut());
                    None
                }
            };
        }
        self.0.event("[\"j\"]");
    }

    fn attempt(&mut self, parts: &Try, mut atoms: Option<&mut Vec<String>>) {
        self.0.event("[\"b\"]");
        self.arm(&parts.body, atoms.as_deref_mut());
        if let Some((name, handler)) = &parts.catch {
            self.0.event("[\"e\"]");
            if let Some(name) = name {
                self.bind(std::slice::from_ref(name), "0", handler.line, false);
            }
            self.arm(handler, atoms.as_deref_mut());
        }
        if let Some(other) = &parts.other {
            self.0.event("[\"e\"]");
            self.0.event("[\"f\"]");
            self.arm(other, atoms);
        }
        if let Some(last) = &parts.last {
            self.0.event("[\"e\"]");
            self.statement(last);
        }
        self.0.event("[\"j\"]");
    }

    fn arm(&mut self, arm: &Expr, atoms: Option<&mut Vec<String>>) {
        match atoms {
            Some(atoms) => self.value(arm, atoms),
            None => self.statement(arm),
        }
    }

    fn function(&mut self, expr: &Expr, of: &Expr, body: &Expr) {
        let span = (expr.line, expr.end);
        let of = signature(of);
        let (defined, fallback_params) = match &of.node {
            // `function (x) ... end` has no name.
            Node::Tuple(_) => return self.lambda(None, of, body, span),
            Node::Call(callee, params) => (definition(callee, params), &params[..]),
            _ => (definition(of, &[]), &[][..]),
        };
        match defined {
            Some(defined) => self.definition(defined, body, span),
            None => self.define(format!("<anonymous>@{}", span.0), String::new(), None, fallback_params, body, span),
        }
    }

    fn definition(&mut self, defined: Definition, body: &Expr, span: (u32, u32)) {
        let owner = defined.owner.unwrap_or_else(|| self.0.owner());
        self.define(defined.name, owner, defined.receiver, defined.params, body, span);
    }

    /// `x -> body`, `function (x) body end`, under the name it is given to.
    fn lambda(&mut self, name: Option<String>, params: &Expr, body: &Expr, span: (u32, u32)) {
        let (name, owner) = match name {
            Some(name) => (name, self.0.owner()),
            None => (format!("<anonymous>@{}", span.0), String::new()),
        };
        self.define(name, owner, None, std::slice::from_ref(params), body, span);
    }

    fn define(
        &mut self,
        name: String,
        owner: String,
        receiver: Option<&Expr>,
        params: &[Expr],
        body: &Expr,
        span: (u32, u32),
    ) {
        let mut names = Vec::with_capacity(params.len() + usize::from(receiver.is_some()));
        if let Some(recv) = receiver {
            declared(recv, &mut names);
        }
        params.iter().for_each(|param| declared(param, &mut names));
        self.0.open_in(name, owner, names, span.0);
        params.iter().for_each(|param| self.default(param));
        self.statement(body);
        self.0.close(span.1);
    }

    /// What a parameter holds when nothing is passed.
    fn default(&mut self, param: &Expr) {
        match &param.node {
            Node::Macro(_, args) | Node::Tuple(args) => args.iter().for_each(|arg| self.default(arg)),
            Node::Assign(param, value, _) => {
                let value = self.merge(value);
                if value != "0" {
                    let mut names = Vec::new();
                    declared(param, &mut names);
                    self.bind(&names, &value, param.line, true);
                }
            }
            _ => {}
        }
    }

    fn called(&mut self, callee: &Expr, input: Option<String>, args: &[Expr], atoms: &mut Vec<String>) {
        let callee = callee.bare();
        if callee.is_include_path() {
            let file = match args {
                [Expr { node: Node::Text(file), .. }] | [_, Expr { node: Node::Text(file), .. }] => Some(file),
                _ => None,
            };
            if let Some(file) = file {
                let (module, alias) = (file.clone(), file.clone());
                let import = Import { line: callee.line, module, alias, kind: IMPORT_STAR, ..Import::default() };
                return self.0.facts().imports.push(import);
            }
        }
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, field, line) => match base.path() {
                Some(base_path) => {
                    let mut full = String::with_capacity(base_path.len() + 1 + field.len());
                    full.push_str(&base_path);
                    full.push('.');
                    full.push_str(field);
                    (full, atom(&base_path), *line)
                }
                None => (format!(".{field}"), self.merge(base), *line),
            },
            Node::Curly(base, of) => {
                of.iter().for_each(|of| self.calls_in(of, atoms));
                return self.called(base, input, args, atoms);
            }
            // `f(x)(y)`, `+(a, b)`: what is called has no name to follow.
            _ => {
                atoms.extend(input.filter(|input| input != "0"));
                self.value(callee, atoms);
                return args.iter().for_each(|arg| self.value(arg, atoms));
            }
        };
        let index = self.0.call(path, line);
        let args = self.arguments(args, input);
        atoms.push(call_json(index, &receiver, &args));
    }

    fn arguments(&mut self, args: &[Expr], input: Option<String>) -> Vec<String> {
        let mut out = Vec::with_capacity(args.len() + usize::from(input.is_some()));
        if let Some(input) = input {
            out.push(input);
        }
        for arg in args {
            out.push(match &arg.node {
                Node::Assign(name, value, false) => {
                    if let Some(key) = name.name_str() {
                        let value = self.merge(value);
                        let mut buf = String::with_capacity(10 + key.len() + value.len());
                        buf.push_str("[\"k\",");
                        push_string(&mut buf, key);
                        buf.push(',');
                        buf.push_str(&value);
                        buf.push(']');
                        buf
                    } else if let Some(key) = name.name() {
                        let value = self.merge(value);
                        let mut buf = String::with_capacity(10 + key.len() + value.len());
                        buf.push_str("[\"k\",");
                        push_string(&mut buf, &key);
                        buf.push(',');
                        buf.push_str(&value);
                        buf.push(']');
                        buf
                    } else {
                        self.merge(arg)
                    }
                }
                _ => self.merge(arg),
            });
        }
        out
    }

    fn import(&mut self, paths: &[Path], line: u32) {
        let mut from: Option<&Path> = None;
        for path in paths {
            if path.from {
                from = Some(path);
                continue;
            }
            let module = match from {
                Some(base) if base.module.ends_with('.') => format!("{}{}", base.module, path.module),
                Some(base) => format!("{}.{}", base.module, path.module),
                None => path.module.clone(),
            };
            let alias = match &path.alias {
                Some(alias) => alias.clone(),
                // `import A.B: C.d` binds `d`, not the whole `C.d` path.
                None => path.module.rsplit('.').next().unwrap_or_default().to_string(),
            };
            self.0.facts().imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        let span = (expr.line, expr.end);
        if let (Node::Call(callee, params), false) = (&signature(target).node, reads) {
            return match definition(callee, params) {
                Some(defined) => self.definition(defined, value, span),
                None => self.define(format!("<anonymous>@{}", span.0), String::new(), None, params, value, span),
            };
        }
        if let (Node::Name(name), Node::Lambda(params, body), false) = (&target.node, &value.node, reads) {
            return self.lambda(Some(name.clone()), params, body, span);
        }
        let value = self.merge(value);
        let (mut names, mut calls, mut weak) = (Vec::new(), Vec::new(), reads);
        self.targets(target, &mut names, &mut calls, &mut weak);
        self.effect(&merged(calls), expr.line);
        self.bind(&names, &value, expr.line, weak);
    }

    /// The names an assignment stores into, and the calls made to get there. It
    /// is weak when what the name held before is still in it.
    fn targets(&mut self, target: &Expr, names: &mut Vec<String>, calls: &mut Vec<String>, weak: &mut bool) {
        match &target.node {
            Node::Tuple(items) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            Node::Name(name) => names.push(name.clone()),
            Node::Member(base, ..) => {
                if let Some(path) = target.path() {
                    names.push(path);
                } else {
                    *weak = true;
                    self.targets(base, names, calls, weak);
                }
            }
            Node::Typed(Some(inner), _) | Node::Interpolated(inner) | Node::Curly(inner, _) => {
                self.targets(inner, names, calls, weak);
            }
            Node::Index(base, inner) => {
                inner.iter().for_each(|inner| self.calls_in(inner, calls));
                *weak = true;
                self.targets(base, names, calls, weak);
            }
            _ => self.calls_in(target, calls),
        }
    }
}
