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
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len());
        for &byte in text {
            if byte != b'`' {
                out.push(byte.to_ascii_lowercase() as char);
            }
        }
        return out;
    }
    let kept: Vec<u8> = text.iter().filter(|byte| **byte != b'`').map(u8::to_ascii_lowercase).collect();
    String::from_utf8_lossy(&kept).into_owned()
}

fn plain(text: &[u8]) -> String {
    if !text.contains(&b'`') {
        return String::from_utf8_lossy(text).into_owned();
    }
    String::from_utf8_lossy(text).replace('`', "")
}

fn named(name: String, line: u32) -> Expr {
    Expr::new(Node::Name(name), line, line)
}

/// `$a`, `${a b}`, `$script:a`, `$env:A`, `@a`. What a scope holds goes by its
/// name alone; `env:` and its like are places of their own.
fn bare(variable: &[u8]) -> String {
    let raw = variable.get(1..).unwrap_or_default();
    let raw = raw.strip_prefix(b"{").and_then(|s| s.strip_suffix(b"}")).unwrap_or(raw);
    let mut name = lower(raw);
    if let Some(colon) = name.find(':') {
        let scope = &name[..colon];
        if matches!(scope, "" | "script" | "global" | "local" | "private" | "using" | "variable") {
            name.drain(..=colon);
        } else {
            // Safe: `:` is a single ASCII byte, replaced by single ASCII byte `.`.
            unsafe {
                name.as_bytes_mut()[colon] = b'.';
            }
        }
    }
    name
}

pub(crate) fn variable(name: &[u8], line: u32) -> Expr {
    let name = bare(name);
    match name.as_str() {
        "true" | "false" | "null" => Expr::nothing(line, line),
        "this" => named("self".to_string(), line),
        "_" | "psitem" => named(TOPIC.to_string(), line),
        _ => named(name, line),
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

/// True when a generic type's single type argument is its element type.
fn is_collection_type(path: &str) -> bool {
    let tail = path.rsplit('.').next().unwrap_or(path);
    matches!(
        tail,
        "list"
            | "ilist"
            | "ienumerable"
            | "icollection"
            | "ireadonlylist"
            | "ireadonlycollection"
            | "collection"
            | "readonlycollection"
            | "observablecollection"
            | "readonlyobservablecollection"
            | "hashset"
            | "iset"
            | "ireadonlyset"
            | "sortedset"
            | "queue"
            | "stack"
            | "linkedlist"
            | "concurrentbag"
            | "concurrentqueue"
            | "concurrentstack"
            | "blockingcollection"
    )
}

/// True when `text` has a comma outside nested `[...]`.
fn has_top_level_comma(text: &str) -> bool {
    let mut depth = 0u32;
    for byte in text.bytes() {
        match byte {
            b'[' => depth += 1,
            b']' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// The container path and element path of a type literal:
/// - `[Tool]` -> `(Some("tool"), None)`
/// - `[Tool[]]` -> `(None, Some("tool"))`
/// - `[System.Collections.Generic.List[Tool]]` -> `(Some("system.collections.generic.list"), Some("tool"))`
fn type_parts(name: &[u8]) -> (Option<String>, Option<String>) {
    let name = lower(name);
    let inner = name.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap_or(&name).trim();
    let (head, rest) = inner.split_at(inner.find(['[', ',']).unwrap_or(inner.len()));
    let head = head.trim();
    if head.is_empty() {
        return (None, None);
    }
    let base = if head.contains('+') { head.replace('+', ".") } else { head.to_string() };
    if let Some(after_bracket) = rest.strip_prefix('[') {
        if after_bracket.trim_start().starts_with([',', ']']) {
            return (None, Some(base));
        }
        let elem = is_collection_type(&base)
            .then(|| after_bracket.strip_suffix(']').map(str::trim))
            .flatten()
            .filter(|arg| !arg.is_empty() && !has_top_level_comma(arg))
            .and_then(|arg| type_path(arg.as_bytes()));
        return (Some(base), elem);
    }
    (Some(base), None)
}

/// The path of the type `[A.B[C]]`. None for a list of them.
fn type_path(name: &[u8]) -> Option<String> {
    type_parts(name).0
}

fn type_of(name: &[u8], line: u32) -> Option<Expr> {
    let (container, elem) = type_parts(name);
    if container.is_none() && elem.is_none() {
        return None;
    }
    let of = match container {
        Some(path) => named(path, line),
        None => Expr::nothing(line, line),
    };
    let args = match elem {
        Some(elem) => vec![Expr::new(Node::Text(elem), line, line)],
        None => Vec::new(),
    };
    Some(Expr::new(Node::Instance(Box::new(of), args), line, line))
}

/// `name` as a variable that holds a `of`.
fn typed(of: Option<Expr>, name: String, line: u32) -> Expr {
    let start = of.as_ref().map_or(line, |of| of.line);
    Expr::new(Node::Declared(of.map(Box::new), name), start, line)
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
pub(crate) struct Fold<'a> {
    sides: Vec<Expr>,
    casts: Vec<(&'a [u8], u32)>,
    now: Option<Expr>,
    /// `++` stands before the value.
    steps: bool,
    line: u32,
}

impl<'a> Fold<'a> {
    pub(crate) fn new(line: u32) -> Fold<'a> {
        Fold { sides: Vec::new(), casts: Vec::new(), now: None, steps: false, line }
    }

    /// `[A]` before a value, or on its own.
    pub(crate) fn cast(&mut self, name: &'a [u8], line: u32) {
        if self.now.is_some() {
            self.next();
        }
        self.casts.push((name, line));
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
            return last.and_then(|(name, line)| type_of(name, line)).unwrap_or_else(|| Expr::nothing(self.line, self.line));
        };
        match now.node {
            // `([A]$a).b`
            Node::Declared(Some(_), name) => Expr { node: Node::Name(if name == "self" { BASE.to_string() } else { name }), ..now },
            node => Expr { node, ..now },
        }
    }

    pub(crate) fn member(&mut self, name: &[u8], at: u32) {
        let base = self.base();
        if name.is_ascii() && name.len() <= 64 {
            let mut buf = [0u8; 64];
            let mut len = 0;
            for &byte in name {
                if byte != b'`' {
                    buf[len] = byte.to_ascii_lowercase();
                    len += 1;
                }
            }
            self.now = Some(Expr::member(base, &buf[..len], at));
        } else {
            self.now = Some(Expr::member(base, lower(name).as_bytes(), at));
        }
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
        let of = casts.into_iter().rev().find_map(|(name, line)| type_of(name, line));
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
        if !text.contains(&b'`') {
            if let Ok(s) = std::str::from_utf8(text) {
                self.text.push_str(s);
                return;
            }
        }
        self.text.push_str(&plain(text));
    }

    /// The text shows where a variable stands and which one, for paths.
    pub(crate) fn value(&mut self, value: Expr) {
        match value.node {
            Node::Text(text) => return self.text.push_str(&text),
            Node::Name(ref name) => {
                self.text.push('$');
                self.text.push_str(name);
            }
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

/// True for a parameter key that is `name` or a non-empty beginning of it,
/// as PowerShell binds `-Type` to `-TypeName` when it is unambiguous.
fn names_parameter(key: &str, name: &str) -> bool {
    !key.is_empty() && name.starts_with(key)
}

/// The parameters that never take a value, of all commands.
fn is_switch(name: &str) -> bool {
    matches!(
        name,
        "append"
            | "ascustomobject"
            | "asjob"
            | "confirm"
            | "debug"
            | "disablenamechecking"
            | "force"
            | "global"
            | "noclobber"
            | "nonewline"
            | "passthru"
            | "quiet"
            | "raw"
            | "recurse"
            | "skipeditioncheck"
            | "verbose"
            | "wait"
            | "whatif"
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
        let mut name = String::from_utf8_lossy(text).trim_start_matches(['-', '\u{2013}', '\u{2014}', '\u{2015}']).to_ascii_lowercase();
        self.wait = if name.ends_with(':') {
            name.pop();
            Some((name, line))
        } else if is_switch(&name) {
            None
        } else {
            Some((name, line))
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

    /// What the parameter `name`, or a beginning of it, is given.
    fn abbreviated(&self, name: &str) -> Option<&Expr> {
        self.args.iter().find_map(|arg| match &arg.node {
            Node::Pair(key, value) if matches!(&key.node, Node::Text(key) if names_parameter(key, name)) => Some(&**value),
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
        if let Some(found) = self.abbreviated("typename").and_then(of) {
            self.args.retain(|arg| !matches!(&arg.node, Node::Pair(key, _) if matches!(&key.node, Node::Text(key) if names_parameter(key, "typename"))));
            return Some(found);
        }
        let at = self.first().filter(|_| self.abbreviated("comobject").is_none())?;
        let found = of(&self.args[at])?;
        self.args.remove(at);
        Some(found)
    }

    /// The modules that `Import-Module` names.
    fn imported(&self) -> Option<Node> {
        let of = self
            .args
            .iter()
            .find_map(|arg| match &arg.node {
                Node::Pair(key, value)
                    if matches!(
                        &key.node,
                        Node::Text(key)
                            if (key.len() >= 2 && names_parameter(key, "name"))
                                || (key.len() >= 3 && names_parameter(key, "fullyqualifiedname"))
                    ) =>
                {
                    Some(&**value)
                }
                _ => None,
            })
            .or_else(|| Some(&self.args[self.first()?]))?;
        let paths: Option<Vec<String>> = match &of.node {
            Node::Merge(items) => items.iter().map(script).collect(),
            _ => script(of).map(|path| vec![path]),
        };
        Some(imported(paths?, true))
    }
}

fn imported(paths: Vec<String>, open: bool) -> Node {
    let module = |path: String| {
        let path = path.strip_suffix(".psd1").map(str::to_string).unwrap_or(path);
        Module { path, open, ..Module::default() }
    };
    Node::Import(paths.into_iter().map(module).collect())
}

/// The name of the command that `of` says: the file for a path, and what comes
/// after the `\` for one of a module.
fn command_name(of: &Expr) -> Option<String> {
    let text = match &of.node {
        Node::Text(text) => text,
        Node::Instance(text, _) => match &text.node {
            Node::Text(text) => text,
            _ => return None,
        },
        _ => return None,
    };
    let name = text.rsplit(['/', '\\']).next().unwrap_or_default().trim().to_ascii_lowercase();
    match &name[..] {
        "" => None,
        "%" | "foreach" => Some("foreach-object".to_string()),
        "?" | "where" => Some("where-object".to_string()),
        _ => Some(name).filter(|name| !name.contains(['$', ' '])),
    }
}

/// The path that `of` spells. What is not known of it starts with a `$`.
fn spelled(of: &Expr) -> Option<String> {
    let all = |items: &[Expr]| items.iter().map(spelled).collect::<Option<Vec<String>>>();
    match &of.node {
        Node::Text(text) => Some(text.clone()),
        Node::Instance(text, _) => spelled(text),
        Node::Name(name) => Some(format!("${name}")),
        Node::Member(..) => match &of.path()?[..] {
            "myinvocation.mycommand.path" | "myinvocation.mycommand.definition" | "myinvocation.mycommand.source" => Some(format!("{HERE}/$")),
            _ => Some("$".to_string()),
        },
        // `$PSScriptRoot + '\a.ps1'`
        Node::Merge(items) => match &items[..] {
            [_, second] if spelled(second)?.starts_with(['/', '\\']) => Some(all(items)?.concat()),
            _ => None,
        },
        Node::Call(callee, args) => {
            let mut parts = Vec::new();
            for arg in args {
                match &arg.node {
                    Node::Pair(_, value) => parts.push(spelled(value)?),
                    Node::Merge(items) => parts.extend(all(items)?),
                    _ => parts.push(spelled(arg)?),
                }
            }
            match &callee.path()?[..] {
                "join-path" => Some(parts.join("/")),
                "split-path" => {
                    let non_parent = args.iter().any(|arg| match &arg.node {
                        Node::Pair(key, _) => matches!(
                            &key.node,
                            Node::Text(k) if matches!(k.as_str(), "leaf" | "qualifier" | "noqualifier" | "extension" | "leafbase" | "isabsolute")
                        ),
                        _ => false,
                    });
                    if non_parent { None } else { Some(format!("{}/..", parts.first()?)) }
                }
                "resolve-path" | "convert-path" => parts.into_iter().next(),
                _ => None,
            }
        }
        _ => None,
    }
}

/// The file `of` names: `./a.ps1` next to the script, and `a.ps1` if it is not
/// known what it stands in.
fn script(of: &Expr) -> Option<String> {
    let mut path = spelled(of)?;
    if path.contains('\\') {
        path = path.replace('\\', "/");
    }
    if path.contains("$pscommandpath") {
        path = path.replace("$pscommandpath", "$psscriptroot/$");
    }
    if path.starts_with('/') || path.contains([':', '*', '\n']) {
        return None;
    }
    let mut known = false;
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            HERE => (known, parts) = (true, Vec::new()),
            "" | "." => {}
            ".." => match parts.last() {
                Some(&"..") | None => parts.push(".."),
                Some(_) => {
                    parts.pop();
                }
            },
            _ => parts.push(part),
        }
    }
    if let Some(at) = parts.iter().rposition(|part| part.contains('$')) {
        known = false;
        parts.drain(..=at);
    }
    if !known {
        parts.retain(|part| *part != "..");
    }
    let next = known && parts.first() != Some(&"..");
    (!parts.is_empty()).then(|| format!("{}{}", if next { "./" } else { "" }, parts.join("/")))
}

/// `using module a`
pub(crate) fn using(words: &[Expr], line: u32, end: u32) -> Expr {
    let node = match words {
        [Expr { node: Node::Text(kind), .. }, of, ..] if kind.eq_ignore_ascii_case("module") => script(of).map(|path| imported(vec![path], true)),
        _ => None,
    };
    Expr::new(node.unwrap_or(Node::Constant), line, end)
}

/// `[A({ b })]`: of what an attribute is given only the code does something.
pub(crate) fn attribute(args: Vec<Expr>, line: u32, end: u32) -> Option<Expr> {
    let blocks: Vec<Expr> = args.into_iter().filter(|arg| matches!(arg.node, Node::Routine(_))).collect();
    (!blocks.is_empty()).then(|| Expr::new(Node::Merge(blocks), line, end))
}

/// `[of]$name = value` among parameters or in a class.
pub(crate) fn declared(of: Option<&[u8]>, name: &[u8], value: Option<Expr>, line: u32) -> Expr {
    let target = typed(of.and_then(|of| type_of(of, line)), bare(name), line);
    match value {
        Some(value) => Expr::assign(b"=", target, value),
        None => target,
    }
}

/// `param(...)`
pub(crate) fn params(items: Vec<Expr>, line: u32, end: u32) -> Expr {
    Expr::new(Node::Case(items), line, end)
}

/// A script block, or a function with a name. Its parameters may stand in it.
pub(crate) fn routine(name: Option<&[u8]>, params: Vec<Expr>, mut body: Vec<Expr>, line: u32, end: u32) -> Expr {
    let mut params = params;
    if let Some(at) = body.iter().position(|item| matches!(item.node, Node::Case(_))) {
        if let Node::Case(mut found) = body.remove(at).node {
            params.append(&mut found);
        }
    }
    let name = name.map(|name| {
        let name = lower(name);
        name.rsplit_once(':').map_or(name.clone(), |(_, name)| name.to_string())
    });
    Expr::new(Node::Routine(Box::new(Routine { name, params, body, silent: false })), line, end)
}

/// A method: what it does last is not what it results in. `base` is what the
/// constructor of `base` or `this` gets.
pub(crate) fn method(name: &[u8], params: Vec<Expr>, base: Option<(&[u8], Vec<Expr>)>, body: Vec<Expr>, line: u32, end: u32) -> Expr {
    let before = base.map(|(word, args)| {
        let of = if word.eq_ignore_ascii_case(b"base") { BASE.to_string() } else { lower(name) };
        Expr::call(named(of, line), args, line)
    });
    let body = before.into_iter().chain(body).collect();
    let routine = Routine { name: Some(lower(name)), params, body, silent: true };
    Expr::new(Node::Routine(Box::new(routine)), line, end)
}

/// `class name : bases { body }`
pub(crate) fn class(name: &[u8], bases: &[(&[u8], u32)], body: Vec<Expr>, line: u32, end: u32) -> Expr {
    let bases = bases.iter().filter_map(|(base, line)| Some(named(type_path(base)?, *line))).collect();
    Expr::new(Node::Type(Box::new(Type { name: Some(lower(name)), bases, body })), line, end)
}

/// `foreach (target in list) body`
pub(crate) fn walked(target: Expr, list: Expr, body: Expr, line: u32) -> Expr {
    let end = body.end;
    Expr::new(Expr::walked(vec![target, list], 1, body, line), line, end)
}

/// `$_` holds `value` in what comes after.
fn topic(value: Expr) -> Expr {
    Expr::assign(b"=", named(TOPIC.to_string(), value.line), value)
}

/// `switch (of) { test { body } }`. Every test and every arm reads `$_`.
pub(crate) fn switched(of: Vec<Expr>, arms: Vec<(Expr, Expr)>, line: u32, end: u32) -> Expr {
    let of = grouped(of, line, line);
    let reads = |expr: &Expr| match &expr.node {
        Node::Routine(block) => block.body.iter().any(|item| uses(item, TOPIC)),
        _ => uses(expr, TOPIC),
    };
    let of = if arms.iter().any(|(test, body)| reads(test) || reads(body)) { topic(of) } else { Expr::new(Node::Merge(vec![of]), line, line) };
    let arms = arms.into_iter().map(|(test, body)| {
        let other = matches!(&test.node, Node::Text(word) if word.eq_ignore_ascii_case("default"));
        (Some(test).filter(|_| !other), body)
    });
    Expr::body(vec![of, Expr::new(Node::Branch(arms.collect()), line, end)], line, end)
}

/// `try`, `trap`. A handler has the error in `$_`.
pub(crate) fn tried(body: Expr, handlers: Vec<Expr>, last: Option<Expr>, line: u32, end: u32) -> Expr {
    let handlers = handlers.into_iter().map(|handler| (uses(&handler, TOPIC).then(|| TOPIC.to_string()), handler)).collect();
    Expr::new(Node::Try(Box::new(Try { body, handlers, last })), line, end)
}

/// `data name { body }`
pub(crate) fn data(name: Option<&[u8]>, body: Expr) -> Expr {
    match name {
        Some(name) => Expr::assign(b"=", named(lower(name), body.line), body),
        None => body,
    }
}

/// `throw a`, `exit a`: read, and handed to no one.
pub(crate) fn left(value: Option<Expr>, line: u32, end: u32) -> Expr {
    Expr::body(vec![Expr::new(Node::Merge(value.into_iter().collect()), line, end), Expr::nothing(end, end)], line, end)
}

/// `a && b`, `a || b`: the second runs only if the first says so.
pub(crate) fn chained(first: Expr, second: Expr) -> Expr {
    let (line, end) = (first.line, second.end);
    Expr::new(Node::Branch(vec![(Some(first), second)]), line, end)
}

/// `input | value`, which is no command.
pub(crate) fn piped(input: Option<Expr>, value: Expr) -> Expr {
    match input {
        Some(input) => Expr::infix(input, value),
        None => value,
    }
}
