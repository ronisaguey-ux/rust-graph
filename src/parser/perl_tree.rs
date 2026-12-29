//! What is Perl's own in the tree both its readers build: `src/parser/perl.rs`
//! from tokens and `src/deep_facts/perl.rs` from the CST. The nodes are those of
//! D. What the tree records is in `perl_record.rs`.
//!
//! - A path is written with dots: `A::B` is `A.B`, and `$a->{b}` is `a.b`.
//! - `$_` keeps its sign and `@_` does too, so they stay two things.
//! - An `Instance` without arguments is a word that is a function only if the
//!   file has one of that name: `DEBUG`.
//! - The `Pair` of a `Text` and a value is a key and what it holds.
//! - A `Routine` that is `silent` is a block some function runs, `map { ... }`,
//!   and no `sub`.

use super::d_tree::{Expr, Module, Node, Routine, Try, Type};
use crate::lexer::perl_scan::arity;

/// What a function is given, and the first of it: `@_` and `shift`.
pub(crate) const GIVEN: &str = "@_";
/// What a block of `map` or `for` works on.
pub(crate) const TOPIC: &str = "$_";
/// The class that the code being read belongs to.
const OWN: &str = "__PACKAGE__";

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `A::B'c` as `A.B.c`. What is in `main` has no package.
fn dotted(name: &[u8]) -> String {
    let name = text(name).replace("::", ".").replace('\'', ".");
    let name = name.strip_prefix("main.").unwrap_or(&name).trim_matches('.');
    name.to_string()
}

fn path(name: &[u8], line: u32) -> Expr {
    Expr::new(Node::Name(dotted(name)), line, line)
}

/// The function that `&f` names: one of the package, even if the language has
/// one of that name too.
fn marked_path(name: &[u8], line: u32) -> Expr {
    if arity(name).is_some() { named(&format!("self.{}", text(name)), line) } else { path(name, line) }
}

fn named(name: &str, line: u32) -> Expr {
    Expr::new(Node::Name(name.to_string()), line, line)
}

/// The name of a variable without its sign: `$a`, `@{a}`, `$#a`, `%A::b`.
fn bare(variable: &[u8]) -> String {
    match variable {
        b"$_" => return TOPIC.to_string(),
        b"@_" | b"$#_" => return GIVEN.to_string(),
        _ => {}
    }
    let name = variable.strip_prefix(b"$#").filter(|rest| !rest.is_empty()).unwrap_or(&variable[1..]);
    let name = name.trim_ascii();
    let name = name.strip_prefix(b"{").and_then(|name| name.strip_suffix(b"}")).unwrap_or(name).trim_ascii();
    match name.first() {
        Some(first) if first.is_ascii_alphabetic() || matches!(first, b'_' | b':') || *first >= 0x80 => dotted(name),
        // `$1`, `$@`, `$^W`
        _ => format!("${}", text(name)),
    }
}

pub(crate) fn variable(name: &[u8], line: u32) -> Expr {
    named(&bare(name), line)
}

pub(crate) fn declared(name: &[u8], line: u32) -> Expr {
    Expr::declared(bare(name).as_bytes(), line)
}

/// `*a`, which stands for all that has the name `a`. A file handle has one in
/// capitals.
pub(crate) fn glob(name: &[u8], line: u32) -> Expr {
    let name = bare(name);
    if name.bytes().all(|byte| !byte.is_ascii_lowercase()) {
        return Expr::nothing(line, line);
    }
    Expr::declared(name.as_bytes(), line)
}

/// What a function gets if it is given nothing.
fn topical(name: &[u8]) -> bool {
    matches!(
        name,
        b"abs" | b"chomp" | b"chop" | b"chr" | b"cos" | b"exp" | b"hex" | b"int" | b"lc" | b"lcfirst" | b"length" | b"log" | b"lstat" | b"oct"
            | b"ord" | b"print" | b"printf" | b"quotemeta" | b"readlink" | b"ref" | b"rmdir" | b"say" | b"sin" | b"split" | b"sqrt" | b"stat"
            | b"uc" | b"ucfirst" | b"unlink"
    )
}

/// A function that is given nothing, a constant, or the name of a class.
pub(crate) fn word(name: &[u8], line: u32) -> Expr {
    if let Some(name) = name.strip_prefix(b"&") {
        // `&f;` hands on what the function around it was given.
        return Expr::call(marked_path(name, line), vec![named(GIVEN, line)], line);
    }
    let last = name.rsplit(|byte| *byte == b':').next().unwrap_or_default();
    match name {
        b"__PACKAGE__" | b"__CLASS__" => Expr::new(Node::Text(OWN.to_string()), line, line),
        b"__FILE__" | b"__LINE__" | b"__SUB__" | b"wantarray" | b"undef" | b"break" => Expr::nothing(line, line),
        b"shift" | b"pop" => first(named(GIVEN, line), line),
        _ if topical(name) => Expr::call(path(name, line), vec![named(TOPIC, line)], line),
        _ if last.first().is_some_and(u8::is_ascii_lowercase) => Expr::call(path(name, line), Vec::new(), line),
        _ => Expr::new(Node::Instance(Box::new(path(name, line)), Vec::new()), line, line),
    }
}

/// `shift @a`
fn first(of: Expr, end: u32) -> Expr {
    let line = of.line;
    Expr::new(Node::Index(Box::new(of), Vec::new()), line, end)
}

pub(crate) fn class(name: &[u8], line: u32) -> Expr {
    path(name, line)
}

/// The items of a list or a bracket, with their separators.
#[derive(Default)]
pub(crate) struct Items {
    found: Vec<Expr>,
    key: Option<Expr>,
}

impl Items {
    pub(crate) fn push(&mut self, item: Expr) {
        let item = match self.key.take() {
            Some(key) => Expr::pair(key, item),
            None => item,
        };
        self.found.push(item);
    }

    /// `,`, or `=>`, which makes a text before it a key.
    pub(crate) fn separate(&mut self, comma: &[u8]) {
        if comma == b"=>" && self.found.last().is_some_and(|last| matches!(last.node, Node::Text(_))) {
            self.key = self.found.pop();
        }
    }

    pub(crate) fn done(mut self) -> Vec<Expr> {
        self.found.extend(self.key);
        self.found
    }
}

/// What commas hold together, as one value or as a statement.
pub(crate) fn listed(items: Vec<Expr>, line: u32, end: u32) -> Expr {
    let acts = items.len() > 1 && items.iter().any(acts);
    Expr::list(items, acts, line, end)
}

/// True for what does more than to result in something.
fn acts(expr: &Expr) -> bool {
    match &expr.node {
        Node::Assign(..) | Node::Return(_) | Node::Body(_) | Node::Branch(_) | Node::Import(_) => true,
        Node::Merge(items) => items.iter().any(|item| matches!(item.node, Node::Branch(_))),
        _ => false,
    }
}

/// `a or b`, `a && b`. What acts on the right runs only sometimes.
pub(crate) fn logical(left: Expr, right: Expr) -> Expr {
    if !acts(&right) {
        return Expr::infix(left, right);
    }
    let (from, to) = (right.line, right.end);
    Expr::infix(left, Expr::new(Node::Branch(vec![(None, right)]), from, to))
}

/// `a = b`, `a .= b`
pub(crate) fn assign(op: &[u8], left: Expr, right: Expr) -> Expr {
    Expr::assign(op, left, right)
}

/// `a =~ b`: a pattern that replaces writes `a` and not `$_`.
pub(crate) fn matched(left: Expr, right: Expr) -> Expr {
    match right.node {
        Node::Assign(target, value, true) if matches!(&target.node, Node::Name(name) if name == TOPIC) => {
            let (line, end) = (left.line, right.end);
            Expr::new(Node::Assign(Box::new(left), value, true), line, end)
        }
        node => Expr::infix(left, Expr { node, ..right }),
    }
}

/// `op value`. `\&f` names a function and hands on nothing.
pub(crate) fn marked(op: &[u8], value: Expr, line: u32, end: u32) -> Expr {
    match value.node {
        Node::Call(callee, args) if op == b"\\" && hands_on(&args) => Expr::new(Node::Call(callee, Vec::new()), line, end),
        node => Expr { node, ..value }.marked(op, line, end),
    }
}

/// True for the arguments of `&f;`.
fn hands_on(args: &[Expr]) -> bool {
    matches!(args, [Expr { node: Node::Name(name), .. }] if name == GIVEN)
}

/// `@$a`, `@{ ... }`; `&$a` calls what `$a` holds.
pub(crate) fn followed(cast: &[u8], inner: Expr, line: u32, end: u32) -> Expr {
    if cast.trim_ascii() == b"&" {
        return Expr::new(Node::Call(Box::new(inner), vec![named(GIVEN, line)]), line, end);
    }
    Expr { line, end, ..inner }
}

/// What stands in `@{ ... }`.
pub(crate) fn inside(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    if items.len() == 1 { items.remove(0) } else { Expr::body(items, line, end) }
}

/// `$a[0]`, `$a->{b}`. `index` is the bracket with its arrow.
pub(crate) fn element(mut base: Expr, index: &[u8], items: Vec<Expr>, end: u32) -> Expr {
    let line = base.line;
    // `$_[0]` is an element of `@_`: the one that `shift` takes.
    if index.starts_with(b"[") && matches!(&base.node, Node::Name(name) if name == TOPIC) {
        base = named(GIVEN, line);
        if index == b"[0]" {
            return first(base, end);
        }
    }
    if let (true, [Expr { node: Node::Text(key), line: at, .. }]) = (index.ends_with(b"}"), items.as_slice()) {
        let first = key.as_bytes().first().copied().unwrap_or_default();
        if (first.is_ascii_alphabetic() || first == b'_') && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') {
            let at = *at;
            return Expr::new(Node::Member(Box::new(base), key.clone(), at), line, end);
        }
    }
    Expr::new(Node::Index(Box::new(base), items), line, end)
}

/// `base->name`. Without brackets after it, it is `given` nothing.
pub(crate) fn sent(base: Expr, name: &[u8], given: bool, at: u32) -> Expr {
    let line = base.line;
    let base = match &base.node {
        Node::Text(class) if class == OWN => named("self", line),
        Node::Text(class) => path(class.as_bytes(), line),
        // `A->b` where `A` is no function.
        Node::Instance(class, _) => named(&class.path().unwrap_or_default(), line),
        _ => base,
    };
    let member = Expr::new(Node::Member(Box::new(base), dotted(name), at), line, at);
    if given { member } else { Expr::call(member, Vec::new(), at) }
}

/// `$a->$b`: a method, or a function, whose name is not known here.
pub(crate) fn dynamic(base: Expr, method: Expr) -> Expr {
    Expr::infix(base, method)
}

/// `$a->(args)`, `$a->b(args)`, `&$a(args)`
pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
    let line = callee.line;
    match callee.node {
        Node::Call(inner, given) if hands_on(&given) => Expr::new(Node::Call(inner, args), line, end),
        node => Expr::call(Expr { node, ..callee }, args, end),
    }
}

/// `f(args)`, `f args`
pub(crate) fn apply(name: &[u8], mut args: Vec<Expr>, line: u32, end: u32) -> Expr {
    if let Some(name) = name.strip_prefix(b"&") {
        return Expr::call(marked_path(name, line), args, end);
    }
    let blocked = matches!(args.first(), Some(Expr { node: Node::Routine(block), .. }) if block.silent);
    match name {
        b"defined" | b"exists" | b"delete" | b"scalar" | b"undef" => {
            let known = args.into_iter().map(|arg| match arg.node {
                Node::Call(callee, given) if hands_on(&given) => *callee,
                node => Expr { node, ..arg },
            });
            return Expr::new(Node::Merge(known.collect()), line, end);
        }
        b"shift" | b"pop" => {
            let of = if args.is_empty() { named(GIVEN, line) } else { args.remove(0) };
            return Expr { line, ..first(of, end) };
        }
        // The first argument is what they write to.
        b"push" | b"unshift" | b"splice" | b"open" | b"opendir" | b"sysopen" if !args.is_empty() => {
            let target = args.remove(0);
            let value = Expr::call(path(name, line), args, end);
            let reads = !declares(&target);
            return Expr::new(Node::Assign(Box::new(target), Box::new(value), reads), line, end);
        }
        b"goto" => return Expr::new(Node::Return(args.pop().map(Box::new)), line, end),
        b"require" => {
            if let [Expr { node: Node::Text(file), .. }] = args.as_slice() {
                return Expr::new(Node::Import(vec![module(file.clone(), String::new())]), line, end);
            }
        }
        // `map f($_), @a` runs its first argument as a block does.
        b"map" | b"grep" if !blocked && !args.is_empty() => {
            let run = args.remove(0);
            let (from, to) = (run.line, run.end);
            args.insert(0, block(vec![run], from, to));
        }
        // `print {$file} "a"`: the block is the file.
        b"print" | b"printf" | b"say" | b"exec" | b"system" if blocked => {
            if let Node::Routine(block) = args.remove(0).node {
                args.insert(0, Expr::new(Node::Merge(block.body), line, end));
            }
        }
        _ => {}
    }
    Expr::call(path(name, line), args, end)
}

/// `new A(args)` is `A->new(args)`.
pub(crate) fn indirect(method: &[u8], class: Option<Expr>, line: u32, end: u32) -> Expr {
    let Some(class) = class else { return word(method, line) };
    match class.node {
        Node::Call(class, args) => Expr::call(sent(*class, method, true, line), args, end),
        node => sent(Expr { node, ..class }, method, false, end),
    }
}

/// `{ ... }` given to a function.
pub(crate) fn block(body: Vec<Expr>, line: u32, end: u32) -> Expr {
    Expr::new(Node::Routine(Box::new(Routine { body, silent: true, ..Routine::default() })), line, end)
}

/// `sub name (params) { body }`. Without a body it only says that there is one.
pub(crate) fn routine(name: Option<&[u8]>, params: Vec<Expr>, body: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let Some(mut body) = body else { return Expr::nothing(line, end) };
    let holds = |param: Expr| match param.node {
        Node::Constant => Expr::declared(b"_", line),
        node => Expr { node, ..param },
    };
    let mut params: Vec<Expr> = params.into_iter().map(holds).collect();
    if params.is_empty() {
        params = taken(&mut body);
    }
    Expr::new(Node::Routine(Box::new(Routine { name: name.map(dotted), params, body, silent: false })), line, end)
}

fn is_given(expr: &Expr) -> bool {
    matches!(&expr.node, Node::Name(name) if name == GIVEN)
}

/// True for `shift` without a list, which takes from `@_`.
pub(crate) fn is_first(expr: &Expr) -> bool {
    matches!(&expr.node, Node::Index(of, items) if items.is_empty() && is_given(of))
}

/// True for what declares names only: `my $a`, `my ($a, $b)`.
fn declares(target: &Expr) -> bool {
    match &target.node {
        Node::Declared(..) => true,
        Node::Merge(items) => items.iter().all(|item| matches!(item.node, Node::Declared(..) | Node::Constant)),
        _ => false,
    }
}

/// The parameters that the first statements of a function take from `@_`:
/// `my $a = shift; my ($b, $c) = @_;`. What is read of it later is one more.
fn taken(body: &mut Vec<Expr>) -> Vec<Expr> {
    let mut params = Vec::new();
    let mut rest = std::mem::take(body).into_iter().peekable();
    let takes = |statement: &Expr| match &statement.node {
        Node::Assign(target, value, false) if declares(target) => match &value.node {
            Node::Merge(items) => items.first().is_some_and(is_first),
            _ => is_first(value) || is_given(value),
        },
        _ => false,
    };
    while let Some(Expr { node: Node::Assign(target, value, _), line, end, .. }) = rest.next_if(takes) {
        let all = is_given(&value);
        match (target.node, value.node) {
            (Node::Merge(targets), _) => params.extend(targets),
            // `my $a = shift || 1`
            (node, Node::Merge(mut items)) => {
                items.remove(0);
                let value = Expr::new(Node::Merge(items), line, end);
                params.push(Expr::assign(b"=", Expr::new(node, line, line), value));
            }
            (node, _) => params.push(Expr::new(node, line, line)),
        }
        if all {
            break;
        }
    }
    body.extend(rest);
    if body.iter().any(|item| uses(item, GIVEN)) {
        params.push(Expr::declared(GIVEN.as_bytes(), params.first().map_or(1, |first| first.line)));
    }
    params
}

/// True if `name` is read in `expr` and not only in a `sub` of its own.
pub(crate) fn uses(expr: &Expr, name: &str) -> bool {
    match &expr.node {
        Node::Name(found) => found == name,
        Node::Routine(routine) if !routine.silent => false,
        node => {
            let mut found = false;
            node.each(&mut |inner| found = found || uses(inner, name));
            found
        }
    }
}

/// `package A;`, `package A { body }`. The first reaches as far as the
/// statements around it do, which `packaged` puts in it.
pub(crate) fn package(name: &[u8], body: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let name = Some(dotted(name));
    let body = body.map(|body| Expr::body(body, line, end));
    let bases = body.as_ref().map(|body| bases(std::slice::from_ref(body))).unwrap_or_default();
    Expr::new(Node::Type(Box::new(Type { name, bases, body: body.into_iter().collect() })), line, end)
}

/// The statements of a file or of a block, each in the package it is of.
pub(crate) fn packaged(items: Vec<Expr>) -> Vec<Expr> {
    let mut found: Vec<Expr> = Vec::new();
    let mut open: Option<(String, u32, Vec<Expr>)> = None;
    let close = |found: &mut Vec<Expr>, open: Option<(String, u32, Vec<Expr>)>| {
        if let Some((name, line, body)) = open {
            let end = body.last().map_or(line, |last| last.end);
            let bases = bases(&body);
            found.push(Expr::new(Node::Type(Box::new(Type { name: Some(name), bases, body })), line, end));
        }
    };
    for item in items {
        match item.node {
            Node::Type(of) if of.body.is_empty() => {
                close(&mut found, open.take());
                let name = of.name.unwrap_or_default();
                open = (name != "main").then_some((name, item.line, Vec::new()));
            }
            node => open.as_mut().map_or(&mut found, |(_, _, body)| body).push(Expr { node, ..item }),
        }
    }
    close(&mut found, open);
    found
}

/// The classes that the statements of a package say it builds on: `use parent
/// 'A'`, `our @ISA = ('A')`, `extends 'A'`.
fn bases(items: &[Expr]) -> Vec<Expr> {
    let mut found = Vec::new();
    for item in items {
        match &item.node {
            Node::Import(modules) => {
                let classes = modules.iter().filter(|module| module.shown);
                found.extend(classes.map(|module| named(&module.path, item.line)));
            }
            Node::Assign(target, value, _) => {
                let mut names = Vec::new();
                target.names(&mut names);
                names.extend(target.path());
                if names.iter().any(|name| name == "ISA") {
                    texts(value, &mut found);
                }
            }
            Node::Call(callee, args) if matches!(&callee.node, Node::Name(name) if name == "extends" || name == "with") => {
                args.iter().for_each(|arg| texts(arg, &mut found));
            }
            Node::Body(inner) => found.append(&mut bases(inner)),
            _ => {}
        }
    }
    found
}

/// The names of classes in the texts of `expr`.
fn texts(expr: &Expr, found: &mut Vec<Expr>) {
    match &expr.node {
        Node::Text(name) if name.starts_with(|first: char| first.is_alphabetic()) => found.push(path(name.as_bytes(), expr.line)),
        Node::Merge(items) | Node::Call(_, items) => items.iter().for_each(|item| texts(item, found)),
        _ => {}
    }
}

fn module(path: String, name: String) -> Module {
    let alias = if name.is_empty() { path.clone() } else { name.clone() };
    Module { path, alias, name, ..Module::default() }
}

/// `use A::B 'c';`. A module that is given no names hands out what it likes. In
/// Perl a class that is `shown` is one the package builds on.
pub(crate) fn used(keyword: &[u8], name: Option<&[u8]>, args: Vec<Expr>, line: u32, end: u32) -> Expr {
    let Some(name) = name.filter(|_| keyword == b"use") else { return Expr::nothing(line, end) };
    let path = dotted(name);
    if name == b"constant" {
        let mut items = vec![Expr::new(Node::Import(vec![module(path, String::new())]), line, line)];
        items.append(&mut constants(args));
        return Expr::body(items, line, end);
    }
    let mut listed = Vec::new();
    args.iter().for_each(|arg| words(arg, &mut listed));
    let last = name.rsplit(|byte| *byte == b':').next().unwrap_or_default().to_ascii_lowercase();
    let mut found = vec![module(path.clone(), String::new())];
    if matches!(last.as_slice(), b"parent" | b"base") {
        if last.as_slice() == b"base" && listed.iter().any(|word| word == "-base") {
            found[0].shown = true;
        }
        let classes = listed.iter().filter(|class| class.starts_with(|first: char| first.is_alphabetic()));
        found.extend(classes.map(|class| Module { shown: true, ..module(dotted(class.as_bytes()), String::new()) }));
    } else {
        let names = listed.iter().map(|name| name.strip_prefix('&').unwrap_or(name));
        let names = names.filter(|name| name.starts_with(|first: char| first.is_alphabetic() || first == '_'));
        found.extend(names.map(|name| module(path.clone(), name.to_string())));
        // `use A;`, `use A ':all'`. A name in small letters changes the language.
        let tagged = listed.iter().any(|name| name.starts_with(':'));
        found[0].open = (args.is_empty() || tagged) && !path.starts_with(|first: char| first.is_ascii_lowercase());
    }
    let import = Expr::new(Node::Import(found), line, end);
    let given = Expr::new(Node::Merge(args), line, end);
    Expr::body(vec![import, given], line, end)
}

/// The texts that are listed in `expr`, not the keys and what they hold.
fn words(expr: &Expr, found: &mut Vec<String>) {
    match &expr.node {
        Node::Text(word) => found.push(word.clone()),
        Node::Merge(items) => items.iter().for_each(|item| words(item, found)),
        _ => {}
    }
}

/// `use constant A => 1`, `use constant { A => 1, B => 2 }`: each is a function.
fn constants(args: Vec<Expr>) -> Vec<Expr> {
    let constant = |name: &str, body: Vec<Expr>, line: u32| {
        let end = body.last().map_or(line, |last| last.end);
        let routine = Routine { name: Some(name.to_string()), body, ..Routine::default() };
        Expr::new(Node::Routine(Box::new(routine)), line, end)
    };
    let mut found = Vec::new();
    let mut args = args.into_iter();
    let Some(first) = args.next() else { return found };
    let line = first.line;
    match first.node {
        Node::Pair(name, value) => {
            if let Node::Text(name) = &name.node {
                found.push(constant(name, std::iter::once(*value).chain(args).collect(), line));
            }
        }
        Node::Merge(items) => {
            for item in items {
                let line = item.line;
                match item.node {
                    Node::Pair(name, value) => found.extend(match &name.node {
                        Node::Text(name) => Some(constant(name, vec![*value], line)),
                        _ => None,
                    }),
                    Node::Text(name) if found.is_empty() => found.push(constant(&name, Vec::new(), line)),
                    _ => {}
                }
            }
        }
        Node::Text(name) => found.push(constant(&name, args.collect(), line)),
        _ => {}
    }
    found
}

/// `require A::B`
pub(crate) fn required(text: &[u8], line: u32, end: u32) -> Expr {
    let name = text.strip_prefix(b"require").unwrap_or(text).trim_ascii();
    Expr::new(Node::Import(vec![module(dotted(name), String::new())]), line, end)
}

/// `while (<$in>)` reads into `$_`.
fn read(test: Expr) -> Expr {
    let (line, end) = (test.line, test.end);
    match &test.node {
        Node::Call(callee, _) if matches!(&callee.node, Node::Name(name) if name == "readline") => {
            Expr::new(Node::Assign(Box::new(named(TOPIC, line)), Box::new(test), false), line, end)
        }
        _ => test,
    }
}

/// `while (test) { body }`
pub(crate) fn repeated(test: Expr, body: Expr) -> Node {
    Node::While(Box::new(read(test)), Box::new(body))
}

/// `body if test`, `body for list`
pub(crate) fn modified(body: Expr, word: &[u8], test: Expr, line: u32, end: u32) -> Expr {
    let node = match word {
        b"if" | b"unless" => Node::Branch(vec![(Some(test), body)]),
        b"for" | b"foreach" => Expr::walked(vec![named(TOPIC, line), test], 1, body, line),
        // `do { ... } while $a` runs before it tests.
        _ if matches!(body.node, Node::Body(_)) => Expr::repeated(body, Some(test), line),
        _ => repeated(test, body),
    };
    Expr::new(node, line, end)
}

/// `for my $a (list) { body }`, `for (first; test; step) { body }`. `heads` is
/// what each bracket holds, cut at its `;`.
pub(crate) fn looped(variable: Option<Expr>, mut heads: Vec<Vec<Vec<Expr>>>, body: Expr, line: u32) -> Node {
    let mut head = heads.pop().unwrap_or_default();
    if head.len() > 1 {
        return Expr::counted(head, body, line);
    }
    // `for my ($a, $b) (list)`
    let mut names: Vec<Expr> = variable.into_iter().chain(heads.into_iter().flatten().flatten()).collect();
    if names.is_empty() {
        names.push(named(TOPIC, line));
    }
    let parts = names.len();
    names.append(&mut head.pop().unwrap_or_default());
    Expr::walked(names, parts, body, line)
}

/// The handler of a `catch` and the name the error has in it.
pub(crate) fn handler(head: Vec<Expr>, body: Expr) -> (Option<String>, Expr) {
    let name = head.first().and_then(|name| match &name.node {
        Node::Declared(_, name) | Node::Name(name) => Some(name.clone()),
        _ => None,
    });
    (Some(name.unwrap_or_else(|| TOPIC.to_string())), body)
}

/// `eval { ... }`: an error in it ends it and nothing else.
pub(crate) fn attempt(body: Expr) -> Node {
    Node::Try(Box::new(Try { body, handlers: Vec::new(), last: None }))
}
