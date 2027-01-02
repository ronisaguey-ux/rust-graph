//! What a Haskell module records: one writer for both readers, and for those
//! of Elm, whose tree `elm_tree.rs` makes the same.
//!
//! The clauses of a function are the arms of one symbol. A name that nothing
//! around it binds is a function of this module or of another one, so to read
//! it is to call it; `f $ x`, `x >>= f` and `f . g` hand on their values as
//! `f x` does.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use super::fortran::merged;
use super::haskell_tree::{is_variable, Arm, Clause, Constructor, Expr, Imported, Node};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_HIDE, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};


/// How many steps of `f $ g $ x` are followed.
const MAX_STEPS: usize = 64;

/// A chain, and the values it is handed. It is read where they are used.
struct Part<'e> {
    items: &'e [Expr],
    given: Vec<Part<'e>>,
}

/// Where a function is declared.
#[derive(Clone, Copy)]
enum Place<'a> {
    Module,
    /// In the body of a type class.
    Class(&'a str),
    /// In what is written for a type.
    Instance(&'a str),
    Local,
}

pub(crate) struct Writer<'s, S: Sink> {
    sink: &'s mut S,
    elm: bool,
    /// The module hands on all it declares.
    open: bool,
    exports: HashSet<String>,
    /// The types that are exported with all that is in them.
    whole: HashSet<String>,
    /// The modules that are handed on.
    shown: HashSet<String>,
    declared: HashSet<String>,
    /// The types that are imported with all that is in them, by their module.
    brought: Vec<(String, String)>,
    /// The variables that are bound around what is read, and how often.
    bound: HashMap<String, u32>,
    scope: Vec<String>,
}

fn operator(expr: &Expr) -> Option<&str> {
    match &expr.node {
        Node::Operator(name) => Some(name),
        _ => None,
    }
}

/// The name of an operator without the modules before it.
fn bare(name: &str) -> &str {
    let word = |last: char| last.is_alphanumeric() || matches!(last, '_' | '\'' | '#');
    let symbol = |at: usize| name[at..].starts_with(|first: char| !first.is_alphanumeric() && !matches!(first, '.' | '_' | '\''));
    match name.starts_with(char::is_uppercase) && !name.ends_with(word) {
        true => (0..name.len()).filter(|at| name.is_char_boundary(*at)).find(|at| symbol(*at)).map_or(".", |at| &name[at..]),
        false => name,
    }
}

/// The `model` of Elm's `model.user.name`, the `Page.model` of `Page.model.user`.
fn without_fields(name: &str) -> &str {
    let mut from = 0;
    for part in name.split('.') {
        if part.starts_with(|first: char| first.is_lowercase() || first == '_') {
            return &name[..from + part.len()];
        }
        from += part.len() + 1;
    }
    name
}

/// True for an operator that no function of a program stands behind. The dots of
/// a path are all that finds a function, so one with a dot in it cannot be found.
fn is_plain(name: &str, elm: bool) -> bool {
    let op = bare(name);
    matches!(
        op,
        "+" | "-" | "*" | "/" | "^" | "^^" | "**" | "==" | "/=" | "<" | ">" | "<=" | ">=" | "&&" | "||" | ":" | "++" | "<>"
            | "!!" | "%" | "<|>" | ">>" | ">>=" | "=<<" | ">=>" | "<=<" | "$" | "$!" | "&" | "<$>" | "<$!>" | "<&>" | "<*>"
            | "<$" | "$>" | "<*" | "*>" | "->" | "=>" | "::" | "forall"
    ) || if elm {
        matches!(op, "." | "..")
    } else {
        op.contains('.') && !name.ends_with(char::is_alphanumeric)
    }
}

/// The parts between the operators that `splits` holds for, and those.
fn split<'e>(items: &'e [Expr], splits: impl Fn(&str) -> bool) -> (Vec<&'e [Expr]>, Vec<&'e Expr>) {
    let (mut parts, mut operators, mut from) = (Vec::new(), Vec::new(), 0);
    for (at, item) in items.iter().enumerate() {
        if operator(item).is_some_and(|name| splits(bare(name))) {
            parts.push(&items[from..at]);
            operators.push(item);
            from = at + 1;
        }
    }
    parts.push(&items[from..]);
    (parts, operators)
}

impl<'s, S: Sink> Writer<'s, S> {
    pub(crate) fn write(sink: &'s mut S, program: &[Expr]) {
        let elm = sink.facts().tag == "ELM";
        let mut writer = Writer {
            sink,
            elm,
            open: true,
            exports: HashSet::new(),
            whole: HashSet::new(),
            shown: HashSet::new(),
            declared: HashSet::new(),
            brought: Vec::new(),
            bound: HashMap::new(),
            scope: Vec::new(),
        };
        writer.declarations(program, Place::Module);
        // A module hands on what it imports only if it says so. A name it
        // exports and does not declare comes from one of them.
        let borrows = writer.exports.iter().chain(&writer.whole).any(|name| !writer.declared.contains(name));
        let mut shown = writer.shown;
        let whole = writer.whole;
        shown.extend(writer.brought.into_iter().filter(|(_, name)| whole.contains(name)).map(|(module, _)| module));
        for import in &mut writer.sink.facts().imports {
            if import.kind == IMPORT_STAR && (borrows || shown.contains(&import.module) || shown.contains(&import.alias)) {
                import.alias = String::new();
            }
        }
    }

    fn bind(&mut self, names: &[String]) {
        for name in names {
            if let Some(count) = self.bound.get_mut(name) {
                *count += 1;
            } else {
                self.bound.insert(name.clone(), 1);
            }
            self.scope.push(name.clone());
        }
    }

    /// Forgets what has been bound since the scope was `mark` long.
    fn release(&mut self, mark: usize) {
        for name in self.scope.drain(mark..) {
            if let Some(count) = self.bound.get_mut(&name) {
                *count -= 1;
            }
        }
    }

    /// Reads the lines of a module, a `where` or a `let`.
    fn declarations(&mut self, items: &[Expr], place: Place) {
        if matches!(place, Place::Local) {
            let mut names = Vec::new();
            for item in items {
                if let Some(head) = item.clause().and_then(|clause| clause.head.as_ref()) {
                    match head.defines() {
                        Some((name, _)) => names.push(name.to_string()),
                        None => head.declared(&mut names),
                    }
                }
            }
            self.bind(&names);
        }
        let defined: HashSet<&str> = if matches!(place, Place::Class(_)) {
            items.iter().filter_map(|item| Some(item.clause()?.head.as_ref()?.defines()?.0)).collect()
        } else {
            HashSet::new()
        };
        let mut at = 0;
        while at < items.len() {
            let item = &items[at];
            at += 1;
            fn named(item: &Expr) -> Option<(&str, usize)> {
                let found = item.clause()?.head.as_ref()?.defines()?;
                Some((found.0, found.1.len()))
            }
            let Some((name, params)) = named(item) else {
                self.declaration(item, &defined, place);
                continue;
            };
            let from = at - 1;
            while items.get(at).is_some_and(|next| named(next).is_some_and(|next| next.0 == name)) {
                at += 1;
            }
            if params == 0 && matches!(place, Place::Local) {
                items[from..at].iter().for_each(|item| self.stored(item));
                continue;
            }
            let clauses: Vec<&Clause> = items[from..at].iter().filter_map(Expr::clause).collect();
            self.function(name, &clauses, place, item.line, items[at - 1].end);
        }
    }

    fn declaration(&mut self, item: &Expr, defined: &HashSet<&str>, place: Place) {
        match &item.node {
            Node::Equation(_) => self.stored(item),
            Node::Signature(names) => {
                // What a class only names is a function of it as well.
                let Place::Class(_) = place else { return };
                for (name, _) in names.iter().filter_map(Expr::defines).filter(|found| !defined.contains(found.0)) {
                    self.open(name, place, Vec::new(), item.line);
                    self.sink.close(item.end);
                }
            }
            Node::Module(names) => names.iter().for_each(|names| self.exported(names)),
            Node::Import(import) => self.imported(import, item.line),
            Node::Data(name, constructors) => self.data(name, constructors, item),
            Node::Class(class) => {
                self.contain(&class.name, class.bases.clone(), item.line);
                self.sink.close(item.end);
                self.declarations(&class.body, Place::Class(&class.name));
            }
            Node::Instance(of, body) => self.declarations(body, Place::Instance(of)),
            Node::Foreign(name) => {
                self.open(name, place, Vec::new(), item.line);
                self.sink.close(item.end);
            }
            Node::Synonym(clause, matches) if !clause.arms.is_empty() => self.synonym(clause, *matches, item),
            Node::Synonym(..) => {}
            _ => self.statement(item),
        }
    }

    fn exported(&mut self, names: &Expr) {
        let Node::Items(items) = &names.node else { return };
        self.open = false;
        for item in items {
            if let Node::Shown(module) = &item.node {
                self.shown.insert(module.clone());
                continue;
            }
            let (name, inner, all) = listed(item);
            match all {
                true => self.whole.extend(name.clone()),
                false => self.exports.extend(name.clone()),
            }
            self.exports.extend(inner);
        }
    }

    fn imported(&mut self, import: &Imported, line: u32) {
        let module = &import.module;
        let made = |name: &str, alias: &str, kind: u8| Import {
            line,
            module: module.clone(),
            name: name.to_string(),
            alias: alias.to_string(),
            kind,
        };
        let alias = import.alias.as_ref().unwrap_or(module);
        self.sink.facts().imports.push(made("", alias, IMPORT_MODULE));
        let mut open = !import.qualified;
        if let (Some(names), false) = (&import.names, import.hiding) {
            open = false;
            let items = if let Node::Items(items) = &names.node { &items[..] } else { &[] };
            for (name, inner, all) in items.iter().map(listed).filter(|_| !import.qualified) {
                // `T(..)` does not say what else it brings.
                open |= all;
                self.brought.extend(name.iter().filter(|_| all).map(|name| (module.clone(), name.clone())));
                self.sink.facts().imports.extend(name.iter().chain(&inner).map(|name| made(name, name, IMPORT_MODULE)));
                self.declared.extend(name.into_iter().chain(inner));
            }
        }
        if let (Some(names), true) = (&import.names, import.hiding) {
            let items = if let Node::Items(items) = &names.node { &items[..] } else { &[] };
            for (name, inner, _) in items.iter().map(listed) {
                self.sink.facts().imports.extend(name.iter().chain(&inner).map(|name| made(name, alias, IMPORT_HIDE)));
            }
        }
        if open {
            self.sink.facts().imports.push(made("", alias, IMPORT_STAR));
        }
    }

    /// Other modules can use what was just opened, as part of `of` or by name.
    fn expose(&mut self, name: &str, of: Option<&str>) {
        self.declared.insert(name.to_string());
        let whole = of.is_some_and(|of| self.whole.contains(of));
        if self.open || whole || self.exports.contains(name) || self.whole.contains(name) {
            if let Some(symbol) = self.sink.facts().symbols.last_mut() {
                symbol.visibility = VIS_PUBLIC;
            }
        }
    }

    fn contain(&mut self, name: &str, bases: Vec<String>, line: u32) {
        self.sink.contain(name.to_string(), bases, line);
        self.expose(name, None);
    }

    fn open(&mut self, name: &str, place: Place, params: Vec<String>, line: u32) {
        let owner = if let Place::Instance(of) = place { of.to_string() } else { String::new() };
        self.sink.open_in(name.to_string(), owner, params, line);
        match place {
            Place::Module => self.expose(name, None),
            Place::Class(of) => self.expose(name, Some(of)),
            Place::Instance(_) | Place::Local => {}
        }
    }

    /// A type, the functions that make it, and its record field selectors.
    fn data(&mut self, name: &str, constructors: &[Constructor], item: &Expr) {
        if name.is_empty() {
            return;
        }
        self.contain(name, Vec::new(), item.line);
        self.sink.close(item.end);
        let mut seen_fields: Option<HashSet<&str>> = None;
        for made in constructors {
            if made.name != name {
                self.sink.open_in(made.name.clone(), String::new(), made.params.clone(), made.line);
                self.expose(&made.name, Some(name));
                self.sink.close(made.line);
            }
            if made.is_record {
                let seen = seen_fields.get_or_insert_with(|| HashSet::with_capacity(made.params.len()));
                for field in &made.params {
                    if is_variable(field) && field != "_" && !field.contains('.') && seen.insert(field.as_str()) {
                        self.sink.open_in(field.clone(), String::new(), vec!["_".to_string()], made.line);
                        self.expose(field, Some(name));
                        self.sink.close(made.line);
                    }
                }
            }
        }
    }

    fn synonym(&mut self, clause: &Clause, matches: bool, item: &Expr) {
        let Some(made) = clause.head.as_ref().and_then(Expr::constructor) else { return };
        let mut names = Vec::new();
        clause.head.iter().for_each(|head| head.declared(&mut names));
        self.sink.open_in(made.name.clone(), String::new(), names.clone(), item.line);
        self.expose(&made.name, None);
        let mark = self.scope.len();
        self.bind(&names);
        match matches {
            true => clause.arms.iter().for_each(|arm| self.looked(&arm.value)),
            false => self.returned(clause),
        }
        for clause in clause.inner.iter().filter_map(Expr::clause) {
            let mut names = Vec::new();
            clause.head.iter().for_each(|head| head.declared(&mut names));
            self.bind(&names);
            self.returned(clause);
        }
        self.release(mark);
        self.sink.close(item.end);
    }

    fn function(&mut self, name: &str, clauses: &[&Clause], place: Place, line: u32, end: u32) {
        let handed: Vec<Vec<&[Expr]>> =
            clauses.iter().map(|clause| clause.head.as_ref().and_then(Expr::defines).map_or_else(Vec::new, |found| found.1)).collect();
        let arity = handed.iter().map(Vec::len).max().unwrap_or(0);
        let whole = |param: &[Expr]| match param {
            [Expr { node: Node::Name(name), .. }] if is_variable(name) => Some(name.clone()),
            [Expr { node: Node::As(name, _), .. }] => match &name.node {
                Node::Name(name) => Some(name.clone()),
                _ => None,
            },
            _ => None,
        };
        let named = |at: usize| handed.iter().find_map(|params| whole(params.get(at)?));
        let params: Vec<String> = (0..arity).map(|at| named(at).unwrap_or_else(|| "_".to_string())).collect();
        self.open(name, place, params.clone(), line);
        for (at, (clause, handed)) in clauses.iter().zip(&handed).enumerate() {
            if clauses.len() > 1 {
                self.sink.event(if at == 0 { "[\"b\"]" } else { "[\"e\"]" });
            }
            let mark = self.scope.len();
            for (param, given) in params.iter().zip(handed) {
                given.iter().for_each(|given| self.looked(given));
                let mut names = Vec::new();
                given.iter().for_each(|given| given.declared(&mut names));
                self.bind(&names);
                names.retain(|name| name != param);
                if !names.is_empty() {
                    let value = if param == "_" { "0".to_string() } else { atom(param) };
                    self.assign(&names, &value, given[0].line);
                }
            }
            self.returned(clause);
            self.release(mark);
        }
        if clauses.len() > 1 {
            self.sink.event("[\"j\"]");
        }
        self.sink.close(end);
    }

    fn returned(&mut self, clause: &Clause) {
        let mut atoms = Vec::new();
        self.body(clause, &mut atoms);
        let line = clause.arms.last().map_or(0, |arm| arm.value.line);
        let value = merged(atoms);
        if value != "0" {
            self.sink.event(&format!("[\"r\",{line},{value}]"));
        }
    }

    /// `a = b`, `(a, b) = c` in a function or for a whole module.
    fn stored(&mut self, item: &Expr) {
        let Some(clause) = item.clause() else { return };
        let mut names = Vec::new();
        if let Some(head) = &clause.head {
            self.looked(head);
            head.declared(&mut names);
        }
        let mark = self.scope.len();
        let mut atoms = Vec::new();
        self.body(clause, &mut atoms);
        self.release(mark);
        self.store(&names, &merged(atoms), item.line);
    }

    /// The value of a clause: what stands in its `where` comes first.
    fn body(&mut self, clause: &Clause, atoms: &mut Vec<String>) {
        self.declarations(&clause.inner, Place::Local);
        self.arms(&clause.arms, atoms);
    }

    fn arms(&mut self, arms: &[Arm], atoms: &mut Vec<String>) {
        if let [Arm { tests, value }] = arms {
            if tests.is_empty() {
                return self.value(value, atoms);
            }
        }
        for (at, arm) in arms.iter().enumerate() {
            let mark = self.scope.len();
            if at > 0 {
                self.sink.event("[\"e\"]");
            }
            let always = match &arm.tests[..] {
                [] => true,
                [Expr { node: Node::Name(name), .. }] => name == "otherwise" || name == "True",
                _ => false,
            };
            match always {
                true if at > 0 => self.sink.event("[\"f\"]"),
                true => {}
                false => arm.tests.iter().for_each(|test| self.statement(test)),
            }
            if at == 0 {
                self.sink.event("[\"b\"]");
            }
            self.value(&arm.value, atoms);
            self.release(mark);
        }
        if !arms.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    /// The clauses that `value` is matched against.
    fn choose(&mut self, value: &str, clauses: &[Clause], line: u32, atoms: &mut Vec<String>) {
        if clauses.iter().all(|clause| !clause.head.as_ref().is_some_and(Expr::has_declared)) {
            self.effect(value, line);
        }
        for (at, clause) in clauses.iter().enumerate() {
            self.sink.event(if at == 0 { "[\"b\"]" } else { "[\"e\"]" });
            let mark = self.scope.len();
            if let Some(head) = &clause.head {
                self.looked(head);
                self.matched(head, value);
            }
            self.body(clause, atoms);
            self.release(mark);
        }
        if !clauses.is_empty() {
            self.sink.event("[\"j\"]");
        }
    }

    /// Binds the variables of a pattern to what is matched against it.
    fn matched(&mut self, pattern: &Expr, value: &str) -> bool {
        let mut names = Vec::new();
        pattern.declared(&mut names);
        if names.is_empty() {
            return false;
        }
        self.bind(&names);
        self.assign(&names, value, pattern.line);
        true
    }

    /// The functions that a pattern calls: `(f -> x)`.
    fn looked(&mut self, pattern: &Expr) {
        match &pattern.node {
            Node::View(function, pattern) => {
                self.statement(function);
                self.looked(pattern);
            }
            Node::Chain(items) | Node::Items(items) => items.iter().for_each(|item| self.looked(item)),
            Node::As(_, pattern) => self.looked(pattern),
            Node::Record(_, fields) => fields.iter().filter_map(|field| field.1.as_ref()).for_each(|field| self.looked(field)),
            _ => {}
        }
    }

    fn assign(&mut self, names: &[String], value: &str, line: u32) {
        let mut buf = String::with_capacity(24 + value.len() + names.len() * 10);
        let _ = write!(buf, "[\"a\",{line},[");
        for (at, name) in names.iter().enumerate() {
            if at > 0 {
                buf.push(',');
            }
            buf.push_str(&quoted(name));
        }
        let _ = write!(buf, "],{value},0]");
        self.sink.event(&buf);
    }

    fn store(&mut self, names: &[String], value: &str, line: u32) {
        match names.is_empty() {
            true => self.effect(value, line),
            false => self.assign(names, value, line),
        }
    }

    fn effect(&mut self, value: &str, line: u32) {
        if value != "0" {
            self.sink.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    /// A line of a `do`, or what a guard asks.
    fn statement(&mut self, expr: &Expr) {
        match &expr.node {
            Node::Bind(pattern, value) => {
                let value = self.merge(value);
                self.looked(pattern);
                if !self.matched(pattern, &value) {
                    self.effect(&value, expr.line);
                }
            }
            Node::Let(items, None) => self.declarations(items, Place::Local),
            _ => {
                let value = self.merge(expr);
                self.effect(&value, expr.line);
            }
        }
    }

    fn merge(&mut self, expr: &Expr) -> String {
        self.part(Part { items: expr.items(), given: Vec::new() })
    }

    /// Reads an expression for its value: what it names, in order. What it does
    /// on the way there is written first.
    fn value(&mut self, expr: &Expr, atoms: &mut Vec<String>) {
        self.applied(expr.items(), Vec::new(), atoms);
    }

    fn part(&mut self, part: Part) -> String {
        let mut atoms = Vec::new();
        self.applied(part.items, part.given, &mut atoms);
        merged(atoms)
    }

    fn hand_one(&mut self, part: Part, atoms: &mut Vec<String>) {
        let value = self.part(part);
        if value != "0" {
            atoms.push(value);
        }
    }

    /// Adds the values that a function would be handed, if there were one.
    fn hand(&mut self, given: Vec<Part>, atoms: &mut Vec<String>) {
        for part in given {
            self.hand_one(part, atoms);
        }
    }

    /// A value that is handed the values `given`.
    fn one<'e>(&mut self, expr: &'e Expr, given: Vec<Part<'e>>, atoms: &mut Vec<String>) {
        match &expr.node {
            Node::Name(name) => return self.named(name, expr.line, given, atoms),
            Node::Operator(name) if !is_plain(name, self.elm) => return self.named(name, expr.line, given, atoms),
            Node::Chain(items) => return self.applied(items, given, atoms),
            Node::Items(items) if items.len() == 1 => return self.one(&items[0], given, atoms),
            Node::Lambda(params, body) => {
                let value = self.all(given);
                let mark = self.scope.len();
                self.looked(params);
                self.matched(params, &value);
                self.value(body, atoms);
                return self.release(mark);
            }
            Node::Cases(clauses) => {
                let value = self.all(given);
                return self.choose(&value, clauses, expr.line, atoms);
            }
            Node::Constant | Node::Operator(_) | Node::All | Node::Shown(_) => {}
            Node::Record(base, fields) => self.made(base, fields, atoms),
            Node::Items(items) => items.iter().for_each(|item| self.value(item, atoms)),
            Node::View(left, right) => {
                self.value(left, atoms);
                self.value(right, atoms);
            }
            Node::As(_, right) => self.value(right, atoms),
            Node::Comprehension(results, parts) => {
                let mark = self.scope.len();
                parts.iter().for_each(|part| self.statement(part));
                results.iter().for_each(|result| self.value(result, atoms));
                self.release(mark);
            }
            Node::Case(of, clauses) => {
                let value = self.merge(of);
                self.choose(&value, clauses, expr.line, atoms);
            }
            Node::If(arms) => self.arms(arms, atoms),
            Node::Let(items, Some(body)) => {
                let mark = self.scope.len();
                self.declarations(items, Place::Local);
                self.value(body, atoms);
                self.release(mark);
            }
            Node::Do(items) => {
                let mark = self.scope.len();
                if let Some((last, before)) = items.split_last() {
                    before.iter().for_each(|item| self.statement(item));
                    self.value(last, atoms);
                }
                self.release(mark);
            }
            Node::Let(_, None) | Node::Bind(..) => self.statement(expr),
            _ => self.declarations(std::slice::from_ref(expr), Place::Local),
        }
        self.hand(given, atoms);
    }

    fn all(&mut self, given: Vec<Part>) -> String {
        let mut atoms = Vec::new();
        self.hand(given, &mut atoms);
        merged(atoms)
    }

    /// `T {a = 1}` makes a value; `value {a = 1}` is another one like it.
    fn made(&mut self, base: &Expr, fields: &[(String, Option<Expr>)], atoms: &mut Vec<String>) {
        let index = match &base.node {
            Node::Name(name) if !is_variable(name) => Some(self.sink.call(name.clone(), base.line)),
            _ => {
                self.value(base, atoms);
                None
            }
        };
        let mut args = Vec::new();
        for (name, value) in fields {
            let value = value.as_ref().map_or_else(|| atom(name), |value| self.merge(value));
            match index {
                Some(_) => args.push(format!("[\"k\",{},{value}]", quoted(name))),
                None => atoms.extend(Some(value).filter(|value| value != "0")),
            }
        }
        atoms.extend(index.map(|index| format!("[\"c\",{index},0,[{}]]", args.join(","))));
    }

    fn named(&mut self, name: &str, line: u32, given: Vec<Part>, atoms: &mut Vec<String>) {
        let base = without_fields(name);
        if matches!(name, "True" | "False" | "otherwise") {
            return self.hand(given, atoms);
        }
        if given.is_empty() && self.bound.get(base).is_some_and(|count| *count > 0) {
            return atoms.push(atom(name));
        }
        let name = if given.is_empty() { base } else { name };
        let bare_elm_op = self.elm && !name.starts_with(|c: char| c.is_alphanumeric() || c == '_');
        let receiver = if bare_elm_op {
            None
        } else {
            match name.rsplit_once('.') {
                Some((module, _)) if !module.is_empty() => Some(atom(module)),
                _ => None,
            }
        };
        // A call comes before those in what it is handed.
        let index = self.sink.call(name.to_string(), line);
        let recv = receiver.as_deref().unwrap_or("0");
        let mut buf = String::with_capacity(16 + recv.len() + given.len() * 12);
        let _ = write!(buf, "[\"c\",{index},{recv},[");
        for (at, part) in given.into_iter().enumerate() {
            if at > 0 {
                buf.push(',');
            }
            buf.push_str(&self.part(part));
        }
        buf.push_str("]]");
        atoms.push(buf);
    }

    /// A chain that is handed the values `given`. Which operator holds more
    /// tightly is known for those of the language; all others are between them.
    fn applied<'e>(&mut self, items: &'e [Expr], mut given: Vec<Part<'e>>, atoms: &mut Vec<String>) {
        if items.len() < 2 {
            return items.iter().for_each(|item| self.one(item, std::mem::take(&mut given), atoms));
        }
        const APPLY_R: u8 = 1 << 0;
        const BIND_L: u8 = 1 << 1;
        const OTHER: u8 = 1 << 2;
        const NON_DOT: u8 = 1 << 3;
        let mut tiers = 0u8;
        let mut has_op = false;
        for item in items {
            if let Some(name) = operator(item) {
                has_op = true;
                match bare(name) {
                    "$" | "$!" | "=<<" => tiers |= APPLY_R | NON_DOT,
                    ">>=" | "&" | "<&>" | ">>" => tiers |= BIND_L | OTHER | NON_DOT,
                    "." => {}
                    "<$>" | "<$!>" | "<*>" | "<$" | "$>" | "<*" | "*>" => tiers |= NON_DOT,
                    _ => tiers |= OTHER | NON_DOT,
                }
            }
        }
        if !has_op {
            let args = items[1..].iter().map(|item| Part { items: item.items(), given: Vec::new() });
            return self.one(&items[0], args.chain(given).collect(), atoms);
        }
        // `f $ g $ x`
        if tiers & APPLY_R != 0 {
            let (parts, operators) = split(items, |name| matches!(name, "$" | "$!" | "=<<"));
            if operators.len() <= MAX_STEPS {
                return self.handed_on(&parts, given, atoms);
            }
        }
        // `x >>= f >>= g`
        if tiers & BIND_L != 0 {
            let (parts, operators) = split(items, |name| matches!(name, ">>=" | "&" | "<&>" | ">>"));
            if operators.len() <= MAX_STEPS {
                let mut last = Part { items: parts[0], given: Vec::new() };
                for (items, by) in parts[1..].iter().zip(&operators) {
                    let hands = operator(by).is_some_and(|name| bare(name) != ">>");
                    let before = std::mem::replace(&mut last, Part { items, given: Vec::new() });
                    match hands {
                        true => last.given.push(before),
                        false => self.hand_one(before, atoms),
                    }
                }
                given.insert(0, last);
                return self.hand(given, atoms);
            }
        }
        if tiers & OTHER != 0 {
            let (parts, operators) =
                split(items, |name| !matches!(name, "." | "<$>" | "<$!>" | "<*>" | "<$" | "$>" | "<*" | "*>" | "$" | "$!" | "=<<"));
            if !operators.is_empty() {
                return self.combined(&parts, &operators, given, atoms);
            }
        }
        // `f <$> a <*> b`
        if tiers & NON_DOT != 0 {
            let (parts, operators) = split(items, |name| name != ".");
            if !operators.is_empty() {
                let maps = |by: &&Expr| operator(by).is_some_and(|name| matches!(bare(name), "<$>" | "<$!>"));
                let function = operators.iter().position(maps).unwrap_or(parts.len());
                for (at, items) in parts.iter().enumerate().filter(|part| part.0 != function) {
                    let handed = at > function && operator(operators[at - 1]).is_some_and(|name| !matches!(bare(name), "<*" | "*>"));
                    let part = Part { items, given: Vec::new() };
                    match handed {
                        true => given.push(part),
                        false => self.hand_one(part, atoms),
                    }
                }
                return match parts.get(function) {
                    Some(part) => self.applied(part, given, atoms),
                    None => self.hand(given, atoms),
                };
            }
        }
        // `f . g`
        let (parts, operators) = split(items, |_| true);
        if operators.len() > MAX_STEPS {
            parts.iter().for_each(|part| self.applied(part, Vec::new(), atoms));
            return self.hand(given, atoms);
        }
        self.handed_on(&parts, given, atoms);
    }

    /// Hands what each of `parts` makes to the one before it.
    fn handed_on<'e>(&mut self, parts: &[&'e [Expr]], mut given: Vec<Part<'e>>, atoms: &mut Vec<String>) {
        for items in parts[1..].iter().rev() {
            given = vec![Part { items, given }];
        }
        self.applied(parts[0], given, atoms);
    }

    /// `a + b`, `` a `f` b ``: a function of the program is handed both sides.
    fn combined<'e>(&mut self, parts: &[&'e [Expr]], operators: &[&'e Expr], given: Vec<Part<'e>>, atoms: &mut Vec<String>) {
        let elm = self.elm;
        let named = |by: &Expr| operator(by).is_some_and(|name| !is_plain(name, elm));
        let sides = parts.iter().map(|items| Part { items, given: Vec::new() });
        if let [by] = operators {
            if named(by) {
                return self.one(by, sides.chain(given).collect(), atoms);
            }
        }
        for (at, side) in sides.enumerate() {
            if at > 0 && named(operators[at - 1]) {
                self.one(operators[at - 1], Vec::new(), atoms);
            }
            self.hand_one(side, atoms);
        }
        self.hand(given, atoms);
    }
}

/// `T(a, b)` in a list of names: the name, those in it, and if all of them are.
fn listed(item: &Expr) -> (Option<String>, Vec<String>, bool) {
    let name = |item: &Expr| match &item.node {
        Node::Name(name) | Node::Operator(name) => Some(name.clone()),
        Node::Items(items) => items.first().and_then(operator).map(str::to_string),
        _ => None,
    };
    let items = item.items();
    let inner = match items.get(1).map(|inner| &inner.node) {
        Some(Node::Items(inner)) => &inner[..],
        _ => &[],
    };
    let all = inner.iter().any(|item| matches!(item.node, Node::All));
    (items.first().and_then(name), inner.iter().filter_map(name).collect(), all)
}
