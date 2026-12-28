//! What is PowerShell's own in the tree both its readers build:
//! `src/parser/powershell.rs` from tokens and `src/deep_facts/powershell.rs`
//! from the CST. The nodes are those of D. What the tree records is in
//! `powershell_record.rs`.
//!
//! - Names are in small letters: the language does not tell `$A` from `$a`.
//! - An `Instance` of a `Name` is a type: `[A.B]`. An `Instance` of a `Text` is
//!   a string with code in it, and what the code names.
//! - A `Pair` among the arguments of a call is a parameter and what it is given.
//!   One whose key is a `Constant` is what comes in through the `|`.
//! - A `Case` is what `param(...)` declares.
//! - A `Routine` without a name is a script block.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use super::perl_tree::{uses, TOPIC};

/// The base class of the class being read, as `$this` cast to it.
const BASE: &str = "super";
/// What stands for the directory of the script.
const HERE: &str = "$psscriptroot";

/// Text in small letters, without the backticks that escape what they stand
/// before.
fn lower(text: &[u8]) -> String {
    let kept: Vec<u8> = text.iter().filter(|byte| **byte != b'`').map(u8::to_ascii_lowercase).collect();
    String::from_utf8_lossy(&kept).into_owned()
}

fn plain(text: &[u8]) -> String {
    String::from_utf8_lossy(text).replace('`', "")
}

fn named(name: String, line: u32) -> Expr {
    Expr::new(Node::Name(name), line, line)
}

/// `$a`, `${a b}`, `$script:a`, `$env:A`, `@a`. What a scope holds goes by its
/// name alone; `env:` and its like are places of their own.
fn bare(variable: &[u8]) -> String {
    let name = lower(variable.get(1..).unwrap_or_default());
    let name = name.strip_prefix('{').and_then(|name| name.strip_suffix('}')).unwrap_or(&name);
    let (scope, rest) = name.split_once(':').unwrap_or(("", name));
    match scope {
        "" | "script" | "global" | "local" | "private" | "using" | "variable" => rest.to_string(),
        _ => format!("{scope}.{rest}"),
    }
}

pub(crate) fn variable(name: &[u8], line: u32) -> Expr {
    match &bare(name)[..] {
        "true" | "false" | "null" => Expr::nothing(line, line),
        "this" => named("self".to_string(), line),
        "_" | "psitem" => named(TOPIC.to_string(), line),
        name => named(name.to_string(), line),
    }
}

/// `'a'`, `"a"` and `@'...'@` without their quotes.
pub(crate) fn text(quoted: &[u8], line: u32, end: u32) -> Expr {
    let inner = match quoted.strip_prefix(b"@") {
        Some(here) => here.strip_suffix(b"@").unwrap_or(here),
        None => quoted,
    };
    let inner = String::from_utf8_lossy(inner);
    let quote = |letter: char| matches!(letter, '\'' | '"' | '\u{2018}'..='\u{201f}');
    let inner = inner.strip_prefix(quote).unwrap_or(&inner);
    let inner = inner.strip_suffix(quote).unwrap_or(inner);
    Expr::new(Node::Text(inner.to_string()), line, end)
}

/// A word that is given to a command, or the name of a key.
pub(crate) fn word(text: &[u8], line: u32) -> Expr {
    Expr::new(Node::Text(plain(text)), line, line)
}

/// The path of the type `[A.B[C]]`. None for a list of them.
fn type_path(name: &[u8]) -> Option<String> {
    let name = lower(name);
    let name = name.strip_prefix('[').and_then(|name| name.strip_suffix(']')).unwrap_or(&name).trim();
    let (name, rest) = name.split_at(name.find(['[', ',']).unwrap_or(name.len()));
    let list = rest.strip_prefix('[').is_some_and(|rest| rest.trim_start().starts_with([',', ']']));
    (!list && !name.is_empty()).then(|| name.trim().replace('+', "."))
}

fn type_of(name: &[u8], line: u32) -> Option<Expr> {
    let path = named(type_path(name)?, line);
    Some(Expr::new(Node::Instance(Box::new(path), Vec::new()), line, line))
}

/// `name` as a variable that holds a `of`.
fn typed(of: Option<Expr>, name: String, line: u32) -> Expr {
    match of {
        Some(of) => Expr::typed(of, name.as_bytes(), line),
        None => Expr::declared(name.as_bytes(), line),
    }
}

/// True for text that can be written as a member: `$a['b']` is `$a.b`.
fn is_word(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// What one bracket holds: its one statement, or what all of them result in.
pub(crate) fn grouped(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    match items.len() {
        1 => items.remove(0),
        _ => Expr::new(Node::Merge(items), line, end),
    }
}

/// An expression, read from left to right: no operator holds tighter than
/// another here, since all they do is name what their sides name.
pub(crate) struct Fold {
    sides: Vec<Expr>,
    casts: Vec<(Vec<u8>, u32)>,
    now: Option<Expr>,
    /// `++` stands before the value.
    steps: bool,
    line: u32,
}

impl Fold {
    pub(crate) fn new(line: u32) -> Fold {
        Fold { sides: Vec::new(), casts: Vec::new(), now: None, steps: false, line }
    }

    /// `[A]` before a value, or on its own.
    pub(crate) fn cast(&mut self, name: &[u8], line: u32) {
        if self.now.is_some() {
            self.next();
        }
        self.casts.push((name.to_vec(), line));
    }

    pub(crate) fn value(&mut self, value: Expr) {
        if self.now.is_some() {
            self.next();
        }
        self.now = Some(value);
    }

    pub(crate) fn prefix(&mut self, op: &[u8]) {
        self.steps |= matches!(op, b"++" | b"--");
    }

    /// What a `.` or a bracket stands after: a value, or a type.
    fn base(&mut self) -> Expr {
        let Some(now) = self.now.take() else {
            let last = self.casts.pop();
            return last.and_then(|(name, line)| type_of(&name, line)).unwrap_or_else(|| Expr::nothing(self.line, self.line));
        };
        match now.node {
            // `([A]$a).b`
            Node::Declared(Some(_), name) => Expr { node: Node::Name(if name == "self" { BASE.to_string() } else { name }), ..now },
            node => Expr { node, ..now },
        }
    }

    pub(crate) fn member(&mut self, name: &[u8], at: u32) {
        let base = self.base();
        self.now = Some(Expr::member(base, lower(name).as_bytes(), at));
    }

    /// `.$a`, `.'a b'`
    pub(crate) fn part(&mut self, name: Expr) {
        match &name.node {
            Node::Text(text) => self.member(text.as_bytes(), name.line),
            _ => self.index(vec![name], self.line),
        }
    }

    pub(crate) fn index(&mut self, items: Vec<Expr>, end: u32) {
        if let [Expr { node: Node::Text(text), line, .. }] = &items[..] {
            if is_word(text) {
                return self.member(text.as_bytes(), *line);
            }
        }
        let base = self.base();
        let line = base.line;
        self.now = Some(Expr::new(Node::Index(Box::new(base), items), line, end));
    }

    /// `[A]::new(b)` makes an `A`.
    pub(crate) fn call(&mut self, args: Vec<Expr>, end: u32) {
        let base = self.base();
        let callee = match base.node {
            Node::Member(of, name, _) if name == "new" && matches!(of.node, Node::Instance(..)) => *of,
            node => Expr { node, ..base },
        };
        self.now = Some(Expr::call(callee, args, end));
    }

    pub(crate) fn step(&mut self, op: &[u8], end: u32) {
        let base = self.base();
        let line = base.line;
        self.now = Some(base.marked(op, line, end));
    }

    /// An operator or a comma ends a side.
    pub(crate) fn next(&mut self) {
        let casts = std::mem::take(&mut self.casts);
        let steps = std::mem::take(&mut self.steps);
        let Some(side) = self.now.take() else { return };
        let of = casts.into_iter().rev().find_map(|(name, line)| type_of(&name, line));
        let (line, end) = (side.line, side.end);
        let side = match (side.node, of) {
            (Node::Name(name), Some(of)) if !name.contains('.') && name != TOPIC => typed(Some(of), name, end),
            (node, _) => Expr::new(node, line, end),
        };
        self.sides.push(if steps { side.marked(b"++", line, end) } else { side });
    }

    pub(crate) fn finish(mut self, end: u32) -> Expr {
        self.next();
        match self.sides.len() {
            0 => Expr::nothing(self.line, end),
            1 => self.sides.remove(0),
            _ => Expr::new(Node::Merge(self.sides), self.line, end),
        }
    }
}

/// A string or a word with code in it.
pub(crate) struct Mixed {
    text: String,
    values: Vec<Expr>,
    line: u32,
}

impl Mixed {
    pub(crate) fn new(line: u32) -> Mixed {
        Mixed { text: String::new(), values: Vec::new(), line }
    }

    /// What touches the value `first`: `$a.b\c`.
    pub(crate) fn after(first: Expr) -> Mixed {
        let mut mixed = Mixed::new(first.line);
        mixed.value(first);
        mixed
    }

    pub(crate) fn piece(&mut self, text: &[u8]) {
        self.text.push_str(&plain(text));
    }

    /// The text shows where a variable stands and which one, for paths.
    pub(crate) fn value(&mut self, value: Expr) {
        match value.node {
            Node::Text(text) => return self.text.push_str(&text),
            Node::Name(ref name) => self.text.push_str(&format!("${name}")),
            Node::Instance(ref text, _) if matches!(text.node, Node::Text(_)) => {
                if let Node::Text(text) = &text.node {
                    self.text.push_str(text);
                }
            }
            _ => self.text.push('$'),
        }
        self.values.push(value);
    }

    pub(crate) fn finish(self, end: u32) -> Expr {
        let text = Expr::new(Node::Text(self.text), self.line, end);
        if self.values.is_empty() {
            return text;
        }
        Expr::new(Node::Instance(Box::new(text), self.values), self.line, end)
    }
}

/// The parameters that never take a value, of all commands.
fn is_switch(name: &str) -> bool {
    matches!(
        name,
        "append" | "asjob" | "confirm" | "debug" | "force" | "nonewline" | "passthru" | "quiet" | "raw" | "recurse" | "verbose" | "wait" | "whatif"
    )
}

/// A command and what it is given.
pub(crate) struct Command {
    /// `&` or `.`, if one runs it.
    runs: Option<u8>,
    of: Expr,
    args: Vec<Expr>,
    asides: Vec<Expr>,
    /// The parameter that the next value is for.
    wait: Option<(String, u32)>,
}

impl Command {
    pub(crate) fn new(runs: Option<u8>, of: Expr) -> Command {
        Command { runs, of, args: Vec::new(), asides: Vec::new(), wait: None }
    }

    /// `-Name`, and `-Name:` which takes what follows in any case.
    pub(crate) fn option(&mut self, text: &[u8], line: u32) {
        let name = String::from_utf8_lossy(text).trim_start_matches(['-', '\u{2013}', '\u{2014}', '\u{2015}']).to_ascii_lowercase();
        self.wait = match name.strip_suffix(':') {
            Some(name) => Some((name.to_string(), line)),
            None => Some((name, line)).filter(|(name, _)| !is_switch(name)),
        };
    }

    pub(crate) fn value(&mut self, value: Expr) {
        self.args.push(match self.wait.take() {
            Some((name, line)) => Expr::pair(Expr::new(Node::Text(name), line, line), value),
            None => value,
        });
    }

    /// The target of `> a`: read, and given to no parameter.
    pub(crate) fn aside(&mut self, target: Expr) {
        self.asides.push(target);
    }

    /// What the parameter `name` is given.
    fn given(&self, name: &str) -> Option<&Expr> {
        self.args.iter().find_map(|arg| match &arg.node {
            Node::Pair(key, value) if matches!(&key.node, Node::Text(key) if key == name) => Some(&**value),
            _ => None,
        })
    }

    /// The first value without a parameter.
    fn first(&self) -> Option<usize> {
        self.args.iter().position(|arg| !matches!(arg.node, Node::Pair(..)))
    }

    /// `input | command`
    pub(crate) fn finish(mut self, input: Option<Expr>, end: u32) -> Expr {
        let line = self.of.line;
        let path = script(&self.of);
        let name = command_name(&self.of);
        if let Some(input) = input {
            self.args.push(Expr::pair(Expr::nothing(line, line), input));
        }
        if name.as_deref() == Some("new-object") {
            if let Some(made) = self.made(line) {
                self.args.append(&mut self.asides);
                return Expr::call(made, self.args, end);
            }
        }
        if matches!(name.as_deref(), Some("import-module" | "ipmo")) {
            if let Some(found) = self.imported() {
                return Expr::new(found, line, end);
            }
        }
        self.args.append(&mut self.asides);
        let runs = path.filter(|path| path.ends_with(".ps1") || path.ends_with(".psm1"));
        let found = runs.map(|path| Expr::new(imported(vec![path], self.runs == Some(b'.')), line, end));
        if self.runs == Some(b'.') && found.is_some() {
            self.args.insert(0, self.of);
            let values = Expr::new(Node::Merge(self.args), line, end);
            return Expr::body([values].into_iter().chain(found).collect(), line, end);
        }
        let of = match name {
            Some(name) => named(name, line),
            None => self.of,
        };
        let call = Expr::call(of, self.args, end);
        match found {
            Some(found) => Expr::body(vec![found, call], line, end),
            None => call,
        }
    }

    /// The type that `New-Object` makes one of. It is no argument then.
    fn made(&mut self, line: u32) -> Option<Expr> {
        let of = |value: &Expr| match &value.node {
            Node::Text(name) => {
                let name = name.trim_end_matches("[]");
                type_of(name.as_bytes(), line)
            }
            _ => None,
        };
        if let Some(found) = self.given("typename").and_then(of) {
            self.args.retain(|arg| !matches!(&arg.node, Node::Pair(key, _) if matches!(&key.node, Node::Text(key) if key == "typename")));
            return Some(found);
        }
        let at = self.first().filter(|_| self.given("comobject").is_none())?;
        let found = of(&self.args[at])?;
        self.args.remove(at);
        Some(found)
    }

    /// The modules that `Import-Module` names.
    fn imported(&self) -> Option<Node> {
        let of = self.given("name").or_else(|| Some(&self.args[self.first()?]))?;
        let paths: Option<Vec<String>> = match &of.node {
            Node::Merge(items) => items.iter().map(script).collect(),
            _ => script(of).map(|path| vec![path]),
