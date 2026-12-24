//! What a Haskell module records: one writer for both readers.
//!
//! The clauses of a function are the arms of one symbol. A name that nothing
//! around it binds is a function of this module or of another one, so to read
//! it is to call it; `f $ x`, `x >>= f` and `f . g` hand on their values as
//! `f x` does.

use std::collections::{HashMap, HashSet};

use super::fortran::merged;
use super::haskell_tree::{is_variable, Arm, Clause, Constructor, Expr, Imported, Node};
use super::r_record::{atom, quoted, Sink};
use crate::facts::{Import, IMPORT_MODULE, IMPORT_STAR, VIS_PUBLIC};

/// The operators of the language, which combine their sides or hand one to the
/// other, and the marks in a type.
const PLAIN: &[&str] = &[
    "+", "-", "*", "/", "^", "^^", "**", "==", "/=", "<", ">", "<=", ">=", "&&", "||", ":", "++", "<>", "!!", "%", "<|>", ">>",
    ">>=", "=<<", ">=>", "<=<", "$", "$!", "&", "<$>", "<$!>", "<&>", "<*>", "<$", "$>", "<*", "*>", "->", "=>", "::", "forall",
];
/// How many steps of `f $ g $ x` are followed.
const MAX_STEPS: usize = 64;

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

/// True for an operator that no function of a program stands behind. The dots of
/// a path are all that finds a function, so one with a dot in it cannot be found.
fn is_plain(name: &str) -> bool {
    PLAIN.contains(&bare(name)) || bare(name).contains('.') && !name.ends_with(char::is_alphanumeric)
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
        let mut writer = Writer {
            sink,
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
            *self.bound.entry(name.clone()).or_insert(0) += 1;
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
        let defined: HashSet<&str> = items.iter().filter_map(|item| Some(item.clause()?.head.as_ref()?.defines()?.0)).collect();
        items.iter().for_each(|item| self.declaration(item, &defined, place));
    }

    fn declaration(&mut self, item: &Expr, defined: &HashSet<&str>, place: Place) {
        match &item.node {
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
            _ => {}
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
        let mut imports = vec![made("", alias, IMPORT_MODULE)];
        let mut open = !import.qualified;
        if let (Some(names), false) = (&import.names, import.hiding) {
            open = false;
            let items = if let Node::Items(items) = &names.node { &items[..] } else { &[] };
            for (name, inner, all) in items.iter().map(listed).filter(|_| !import.qualified) {
                // `T(..)` does not say what else it brings.
                open |= all;
                self.brought.extend(name.iter().filter(|_| all).map(|name| (module.clone(), name.clone())));
                imports.extend(name.iter().chain(&inner).map(|name| made(name, name, IMPORT_MODULE)));
                self.declared.extend(name.into_iter().chain(inner));
            }
        }
        if open {
            imports.push(made("", alias, IMPORT_STAR));
        }
        self.sink.facts().imports.extend(imports);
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

    /// A type, and the functions that make it.
    fn data(&mut self, name: &str, constructors: &[Constructor], item: &Expr) {
        if name.is_empty() {
            return;
        }
        self.contain(name, Vec::new(), item.line);
        self.sink.close(item.end);
        for made in constructors.iter().filter(|made| made.name != name) {
            self.sink.open_in(made.name.clone(), String::new(), made.params.clone(), made.line);
            self.expose(&made.name, Some(name));
            self.sink.close(made.line);
        }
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
