//! What a Julia program records: one writer for both readers.
//!
//! Everything in Julia is an expression, so a tree is read in one of two ways:
//! for its events, or for the value it hands on.

use super::fortran::merged;
use super::julia_tree::{declared, definition, head, signature, Definition, Expr, Node, Path, Try};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR};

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
                let plain: Vec<String> =
                    args.iter().map(|arg| if structured(arg) { "0".to_string() } else { self.merge(arg) }).collect();
                self.0.event(&format!("[\"x\",{},[\"c\",{index},0,[{}]]]", expr.line, plain.join(",")));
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
                    self.define(format!("@{name}"), owner, params, body, (expr.line, expr.end));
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
            self.0.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn bind(&mut self, names: &[String], value: &str, line: u32, weak: bool) {
        if names.is_empty() {
            return self.effect(value, line);
        }
        let names: Vec<String> = names.iter().map(|name| quoted(name)).collect();
        self.0.event(&format!("[\"a\",{line},[{}],{value},{}]", names.join(","), u8::from(weak)));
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
                atoms.push(format!("[\"c\",{index},0,[{}]]", args.join(",")));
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
                self.0.event(&format!("[\"r\",{},{value}]", expr.line));
            }
            Node::Declare(inner) => self.value(inner, atoms),
            _ => self.statement(expr),
        }
    }

    fn calls_in(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        let mut inner = Vec::new();
        self.value(expr, &mut inner);
        atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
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
        let defined = match &of.node {
            // `function (x) ... end` has no name.
            Node::Tuple(_) => return self.lambda(None, of, body, span),
            Node::Call(callee, params) => definition(callee, params),
            _ => definition(of, &[]),
        };
        match defined {
            Some(defined) => self.definition(defined, body, span),
            None => self.lambda(None, of, body, span),
        }
    }

    fn definition(&mut self, defined: Definition, body: &Expr, span: (u32, u32)) {
        let owner = defined.owner.unwrap_or_else(|| self.0.owner());
        self.define(defined.name, owner, defined.params, body, span);
    }

    /// `x -> body`, `function (x) body end`, under the name it is given to.
    fn lambda(&mut self, name: Option<String>, params: &Expr, body: &Expr, span: (u32, u32)) {
        let (name, owner) = match name {
            Some(name) => (name, self.0.owner()),
            None => (format!("<anonymous>@{}", span.0), String::new()),
        };
        self.define(name, owner, std::slice::from_ref(params), body, span);
    }

    fn define(&mut self, name: String, owner: String, params: &[Expr], body: &Expr, span: (u32, u32)) {
        let mut names = Vec::new();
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
        if let ([Expr { node: Node::Text(file), .. }], Some("include")) = (args, callee.path().as_deref()) {
            let (module, alias) = (file.clone(), file.clone());
            let import = Import { line: callee.line, module, alias, kind: IMPORT_STAR, ..Import::default() };
            return self.0.facts().imports.push(import);
        }
        let (path, receiver, line) = match &callee.node {
            Node::Name(name) => (name.clone(), "0".to_string(), callee.line),
            Node::Member(base, field, line) => match callee.path() {
                Some(path) => (path, base.path().map_or("0".to_string(), |base| atom(&base)), *line),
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
        atoms.push(format!("[\"c\",{index},{receiver},[{}]]", args.join(",")));
    }

    fn arguments(&mut self, args: &[Expr], input: Option<String>) -> Vec<String> {
        let mut out: Vec<String> = input.into_iter().collect();
        for arg in args {
            out.push(match &arg.node {
                Node::Assign(name, value, false) if name.name().is_some() => {
                    let value = self.merge(value);
                    format!("[\"k\",{},{value}]", quoted(&name.name().unwrap_or_default()))
                }
                _ => self.merge(arg),
            });
        }
        out
    }

    fn import(&mut self, paths: &[Path], line: u32) {
        let from = paths.first().filter(|path| path.from);
        for path in &paths[usize::from(from.is_some())..] {
            let module = match from {
                Some(from) if from.module.ends_with('.') => format!("{}{}", from.module, path.module),
                Some(from) => format!("{}.{}", from.module, path.module),
                None => path.module.clone(),
            };
            let alias = match (&path.alias, from) {
                (Some(alias), _) => alias.clone(),
                (None, Some(_)) => path.module.clone(),
                (None, None) => module.rsplit('.').next().unwrap_or_default().to_string(),
            };
            self.0.facts().imports.push(Import { line, module, alias, kind: IMPORT_MODULE, ..Import::default() });
        }
    }

    fn assign(&mut self, expr: &Expr, target: &Expr, value: &Expr, reads: bool) {
        let span = (expr.line, expr.end);
        if let (Node::Call(callee, params), false) = (&signature(target).node, reads) {
            return match definition(callee, params) {
                Some(defined) => self.definition(defined, value, span),
                None => self.lambda(None, &signature(target), value, span),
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
        match (&target.node, target.path()) {
            (Node::Tuple(items), _) => items.iter().for_each(|item| self.targets(item, names, calls, weak)),
            (_, Some(path)) => names.push(path),
            (Node::Typed(Some(inner), _) | Node::Interpolated(inner) | Node::Curly(inner, _), _) => {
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
