//! PHP from tokens: statements, and one expression parser over the precedence
//! table of the language.
//!
//! `php_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `php_record.rs`;
//! `src/deep_facts/php.rs` builds the same tree off the CST.

use super::d_tree::{Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::php_record::Writer;
use super::php_tree::{
    argument, assign, branches, callee, declared, handler, header, hooked, imported, included, infix, is_shown, item, keyword, made, mark_shown, matched, member,
    name, namespace, parameter, prefixed, property, reference, routine, string, thrown, traits, typed, walked, Arm, Code, Hook, Key, Word,
};
use super::Parser;
use crate::lexer::php_scan::Level;
use crate::lexer::php_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const PAIR: u8 = 1;
const VALUE: u8 = 3;
const PREFIX: u8 = 16;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Late => 2,
        Level::Null => 4,
        Level::Either => 5,
        Level::Both => 6,
        Level::Or => 7,
        Level::Xor => 8,
        Level::And => 9,
        Level::Equal => 10,
        Level::Compare => 11,
        Level::Concat => 12,
        Level::Shift => 13,
        Level::Plus => 14,
        Level::Times => 15,
    }
}

struct Reader<'a> {
    src: &'a [u8],
    toks: Vec<(Token, u32, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_php(&mut self) {
        let raw = cut(self.src);
        let mut toks = Vec::with_capacity(raw.len() / 2);
        let mut line = 1u32;
        for token in raw {
            let start_line = line;
            let mut newlines = 0u32;
            for &byte in &self.src[token.start..token.end] {
                if byte == b'\n' {
                    newlines += 1;
                }
            }
            line += newlines;
            if !matches!(token.class, Class::Blank | Class::Comment | Class::Tag | Class::Markup) {
                toks.push((token, start_line, line));
            }
        }
        let mut reader = Reader { src: self.src, toks, at: 0, depth: 0, line: 1 };
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            items.append(&mut reader.lines(false));
            reader.at += 1;
        }
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &Expr::body(items, 1, line));
    }
}

impl<'a> Reader<'a> {
    #[inline]
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|(token, _, _)| token.class)
    }

    #[inline]
    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |(token, _, _)| &self.src[token.start..token.end])
    }

    /// The keyword that comes next, if one does.
    #[inline]
    fn word(&self) -> Word {
        if self.class() == Some(Class::Keyword) { keyword(self.text()) } else { Word::EMPTY }
    }

    #[inline]
    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line, _)| *line)
    }

    #[inline]
    fn bump(&mut self) -> &'a [u8] {
        if let Some((token, _, end_line)) = self.toks.get(self.at) {
            let text = &self.src[token.start..token.end];
            self.line = *end_line;
            self.at += 1;
            text
        } else {
            b""
        }
    }

    fn accept(&mut self, class: Class) -> bool {
        let found = self.class() == Some(class);
        if found {
            self.bump();
        }
        found
    }

    fn opens(&self, bracket: Bracket) -> bool {
        self.class() == Some(Class::Open(bracket))
    }

    fn accept_word(&mut self, word: &[u8]) -> bool {
        self.word().as_slice() == word && self.accept(Class::Keyword)
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                matches!(self.word().as_slice(), b"function" | b"fn" | b"match" | b"throw" | b"include" | b"yield" | b"new")
            }
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::List),
            Some(Class::Name | Class::Variable | Class::Constant | Class::Text | Class::Broken | Class::Quote | Class::Prefix) => true,
            Some(Class::Type | Class::Declared) => true,
            _ => false,
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                let word = self.word();
                let item = || self.toks.get(self.at + 1).is_some_and(|(token, _, _)| token.class == Class::Item);
                let clause = matches!(word.as_slice(), b"else" | b"elseif" | b"as" | b"catch" | b"finally" | b"extends" | b"default");
                !clause && !word.as_slice().starts_with(b"end") && (word.as_slice() != b"case" || item())
            }
            Some(Class::Namespace | Class::Import | Class::Directive | Class::Traits | Class::Open(Bracket::Block)) => true,
            _ => self.starts(),
        }
    }

    /// The statements up to the end of the block, which is left standing. One
    /// without braces ends at a word: `endif`, `else`.
    fn lines(&mut self, colon: bool) -> Vec<Expr> {
        let (mut items, mut modifiers) = (Vec::new(), Vec::new());
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let word = self.word();
            if colon && (word.as_slice().starts_with(b"end") || word.as_slice().starts_with(b"else")) {
                break;
            }
            if self.class() == Some(Class::Modifier) {
                modifiers.push(self.bump());
            } else if self.begins() {
                let item = self.statement();
                items.push(mark_shown(item, is_shown(&modifiers)));
                modifiers.clear();
            } else if let Some(item) = self.label().or_else(|| self.attributes()) {
                items.push(item);
            } else {
                self.at += 1;
            }
        }
        items
    }

    /// The statements in the bracket that opens here, if it does.
    fn block(&mut self, bracket: Bracket) -> Option<Vec<Expr>> {
        self.accept(Class::Open(bracket)).then(|| {
            let items = self.lines(false);
            self.accept(Class::Close(bracket));
            items
        })
    }

    /// The block of a `try` and its like.
    fn braced(&mut self) -> Expr {
        let line = self.here();
        let items = self.block(Bracket::Block).unwrap_or_default();
        Expr::body(items, line, self.line)
    }

    /// `case a:`, `default:`
    fn label(&mut self) -> Option<Expr> {
        let line = self.here();
        let values = if self.accept_word(b"case") {
            if self.starts() { vec![self.expression(ANY)] } else { Vec::new() }
        } else if self.accept_word(b"default") {
            Vec::new()
        } else {
            return None;
        };
        self.accept(Class::Colon);
        Some(self.expr(Node::Case(values), line))
    }

    /// `#[A(b)]`: what declares a declaration, not what runs.
    fn attributes(&mut self) -> Option<Expr> {
        let line = self.here();
        self.opens(Bracket::Attribute).then(|| {
            let _ = self.items(Bracket::Attribute);
            Expr::nothing(line, self.line)
        })
    }

    /// `: a; b;`, up to the word that ends it.
    fn colon_block(&mut self) -> Expr {
        let line = self.here();
        self.accept(Class::Colon);
        if self.depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let items = self.lines(true);
        self.depth -= 1;
        Expr::body(items, line, self.line)
    }

    /// What a clause holds: a block or one statement.
    fn body(&mut self) -> Expr {
        let line = self.line;
        loop {
            let before = self.accept(Class::Modifier) || self.accept(Class::Label);
            if !before && (self.begins() || self.label().or_else(|| self.attributes()).is_none()) {
                break;
            }
        }
        if self.class() == Some(Class::Colon) {
            return self.colon_block();
        }
        if self.accept(Class::End) || !self.begins() {
            return Expr::nothing(line, self.line);
        }
        let found = self.statement();
        // `if (a) b; else c;`
        self.accept(Class::End);
        found
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let class = |at: usize| self.toks.get(at).map(|(token, _, _)| token.class);
        let next = self.at + 1;
        let named = class(next + usize::from(class(next) == Some(Class::Modifier))) == Some(Class::Routine);
        let found = match self.class() {
            Some(Class::Open(Bracket::Block)) => self.braced(),
            Some(Class::Directive) => {
                self.bump();
                self.accept(Class::Colon);
                Expr::nothing(line, self.line)
            }
            Some(Class::Namespace) => {
                let of = namespace(self.bump(), line);
                let items = self.block(Bracket::Block).unwrap_or_default();
                Expr::body(std::iter::once(of).chain(items).collect(), line, self.line)
            }
            Some(Class::Import) => {
                let node = imported(self.bump());
                self.expr(node, line)
            }
            Some(Class::Traits) => {
                let node = traits(self.bump());
                self.expr(node, line)
            }
            Some(Class::Keyword) if named => {
                self.bump();
                self.accept(Class::Modifier);
                let name = self.bump();
                self.routine(Some(name), line)
            }
            Some(Class::Keyword) if !self.starts() => self.keyword(line),
            _ => {
                let items = self.listed();
                let hooks = self.hooks();
                property(items, hooks, line, self.line)
            }
        };
        self.depth -= 1;
        found
    }

    /// `a, b`
    fn listed(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.starts() {
            items.push(self.expression(ANY));
            if !self.accept(Class::Comma) {
                break;
            }
        }
        items
    }

    /// `(params): of { ... }`, from the parameters on.
    fn routine(&mut self, name: Option<&[u8]>, line: u32) -> Expr {
        let params = self.params();
        let mut ret = None;
        while self.class() == Some(Class::Modifier) {
            let text = self.bump();
            if let Some(ty) = text.strip_prefix(b":") {
                ret = Some(ty);
            }
        }
        let code = self.code();
        routine(name, params, ret, code, line, self.line)
    }

    /// What a function does: a block, or the value after `=>`.
    fn code(&mut self) -> Option<Code> {
        if self.accept(Class::Arrow) {
            return self.starts().then(|| Code::Value(self.expression(VALUE)));
        }
        self.block(Bracket::Block).map(Code::Block)
    }

    fn params(&mut self) -> Vec<Expr> {
        let (mut params, mut modifiers) = (Vec::new(), Vec::new());
        if !self.accept(Class::Open(Bracket::Params)) {
            return params;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.class() == Some(Class::Modifier) {
                modifiers.push(self.bump());
            } else if self.starts() {
                let param = self.expression(ANY);
                params.push(parameter(&modifiers, param));
                modifiers.clear();
            } else if self.opens(Bracket::Hooks) {
                let hooks = self.hooks();
                hooked(&mut params, hooks);
            } else if self.attributes().is_none() {
                self.at += 1;
            }
        }
        self.accept(Class::Close(Bracket::Params));
        params
    }

    /// `{ get => a; set(A $value) { ... } }`
    fn hooks(&mut self) -> Vec<Hook<'a>> {
        let mut hooks = Vec::new();
        if !self.accept(Class::Open(Bracket::Hooks)) {
            return hooks;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            if self.class() == Some(Class::Routine) {
                let word = self.bump();
                let params = self.params();
                let code = self.code();
                hooks.push(Hook { word, params, code, line, end: self.line });
            } else if self.attributes().is_none() {
                self.at += 1;
            }
        }
        self.accept(Class::Close(Bracket::Hooks));
        hooks
    }

    /// What stands in a bracket, from its opening token on, with the items
    /// between each `;` or `as` apart.
    fn parts(&mut self, bracket: Bracket) -> Vec<Vec<Expr>> {
        let mut parts = vec![Vec::new()];
        if !self.accept(Class::Open(bracket)) {
            return parts;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            let found = if self.class() == Some(Class::Key) {
                let key = self.bump();
                let value = self.starts().then(|| self.expression(ANY));
                argument(key, value, line)
            } else if self.starts() {
                self.expression(ANY)
            } else {
                if self.class() == Some(Class::End) || self.word().as_slice() == b"as" {
                    parts.push(Vec::new());
                }
                if self.attributes().is_none() {
                    self.at += 1;
                }
                continue;
            };
            parts.last_mut().expect("there is a first part").push(found);
        }
        self.accept(Class::Close(bracket));
        parts
    }

    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        if self.depth >= MAX_DEPTH || !self.opens(bracket) {
            return Vec::new();
        }
        self.depth += 1;
        let items = self.parts(bracket).into_iter().flatten().collect();
        self.depth -= 1;
        items
    }

    /// What an `if` or its like tests.
    fn test(&mut self) -> Expr {
        let line = self.here();
        let items = self.items(Bracket::Head);
        Expr::list(items, false, line, self.line)
    }

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.word();
        self.bump();
        let node = match word.as_slice() {
            b"class" | b"interface" | b"trait" | b"enum" => {
                let name = (self.class() == Some(Class::Declared)).then(|| self.bump());
                let bases = self.bases();
                header(name, bases, self.block(Bracket::Members).unwrap_or_default())
            }
            b"case" => {
                let name = self.bump();
                let value = (self.accept(Class::Assign) && self.starts()).then(|| self.expression(ANY));
                return item(name, value, line);
            }
            b"if" => {
                let test = self.test();
                let mut arms = vec![(Some(test), self.body())];
                while self.accept_word(b"elseif") {
                    let test = self.test();
                    arms.push((Some(test), self.body()));
                }
                if self.accept_word(b"else") {
                    arms.push((None, self.body()));
                }
                self.accept_word(b"endif");
                branches(arms)
            }
            b"while" => {
                let test = self.test();
                let body = self.body();
                self.accept_word(b"endwhile");
                Node::While(Box::new(test), Box::new(body))
            }
            b"do" => {
                let body = self.body();
                let test = (self.accept_word(b"while") && self.opens(Bracket::Head)).then(|| self.test());
                Expr::repeated(body, test, line)
            }
            b"for" => {
                let head = self.parts(Bracket::Head);
                let body = self.body();
                self.accept_word(b"endfor");
                Expr::counted(head, body, line)
            }
            b"foreach" => {
                let mut head = self.parts(Bracket::Head).into_iter();
                let list = head.next().unwrap_or_default();
                let body = self.body();
                self.accept_word(b"endforeach");
                walked(list, head.flatten().collect(), body, line)
            }
            b"switch" => {
                let of = self.test();
                let body = if self.class() == Some(Class::Colon) { self.colon_block() } else { self.braced() };
                self.accept_word(b"endswitch");
                Expr::switched(of, body, line, self.line)
            }
            b"try" => {
                let mut found = Try { body: self.braced(), handlers: Vec::new(), last: None };
                while self.accept_word(b"catch") {
                    let head = self.items(Bracket::Head);
                    found.handlers.push(handler(head, self.braced()));
                }
                found.last = self.accept_word(b"finally").then(|| self.braced());
                Node::Try(Box::new(found))
            }
            b"return" => {
                while self.attributes().is_some() {}
                Node::Return(self.starts().then(|| Box::new(self.expression(ANY))))
            }
            b"unset" => {
                let args = self.items(Bracket::Call);
                return Expr::call(name(b"unset", line), args, self.line);
            }
            // `echo a, b`, `static $a = b`, `const A = b`
            _ => {
                if word.as_slice() == b"const" {
                    self.accept(Class::Type);
                }
                let items = self.listed();
                return Expr::list(items, true, line, self.line);
            }
        };
        self.expr(node, line)
    }

    /// `extends A implements B, C`
    fn bases(&mut self) -> Vec<Expr> {
        let mut bases = Vec::new();
        loop {
            let line = self.here();
            match self.class() {
                Some(Class::Type) => bases.push(name(self.bump(), line)),
                Some(Class::Modifier | Class::Comma) => drop(self.bump()),
                Some(Class::Keyword) if self.word().as_slice() == b"extends" => drop(self.bump()),
                _ => return bases,
            }
        }
    }

    fn expression(&mut self, least: u8) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let is_variable = self.class() == Some(Class::Variable);
        let mut left = self.operand();
        while let Some(class) = self.class() {
            left = match class {
                Class::Arrow if PAIR >= least => {
                    self.bump();
                    let right = self.expression(PAIR + 1);
                    Expr::pair(left, right)
                }
                Class::Assign => {
                    let op = self.bump();
                    while self.attributes().is_some() {}
                    let right = self.expression(VALUE);
                    assign(op, left, right)
                }
                Class::Choice if VALUE >= least => {
                    self.bump();
                    let chosen = self.expression(ANY);
                    self.accept(Class::Otherwise);
                    let other = self.expression(VALUE);
                    Expr::choice(left, chosen, other)
                }
                Class::Infix(level) if power(level) >= least => {
                    let op = self.bump();
                    let right = self.expression(power(level) + u8::from(level != Level::Null));
                    infix(op, left, right)
                }
                Class::Postfix => {
                    let op = self.bump();
                    left.marked(op, line, self.line)
                }
                Class::Dot => self.step(left),
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(callee(left, is_variable), args, self.line)
                }
                Class::Open(Bracket::Index) => {
                    let inner = self.items(Bracket::Index);
                    self.expr(Node::Index(Box::new(left), inner), line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// `->a`, `::$b`, `->{c}`
    fn step(&mut self, base: Expr) -> Expr {
        let op = self.bump();
        match self.key() {
            Some(key) => member(base, op, key, self.line),
            None => base,
        }
    }

    fn key(&mut self) -> Option<Key<'a>> {
        let mut computed = 0;
        while self.accept(Class::Prefix) {
            computed += 1;
        }
        let line = self.here();
        let key = match self.class() {
            Some(Class::Name | Class::Variable) => Key::Word(self.bump(), line),
            Some(Class::Open(Bracket::Group)) => Key::Code(self.items(Bracket::Group)),
            _ => return None,
        };
        Some((0..computed).fold(key, |key, _| key.computed()))
    }

    /// The code in a string, from its quote on.
    fn pieces(&mut self) -> Vec<Expr> {
        let mut parts = Vec::new();
        self.bump();
        while !self.accept(Class::Unquote) && self.class().is_some() {
            let line = self.here();
            match self.class() {
                Some(Class::Reference) => parts.push(reference(self.bump(), line)),
                Some(Class::Open(Bracket::Code)) => {
                    let items = self.items(Bracket::Code);
                    parts.push(Expr::list(items, false, line, self.line));
                }
                _ => drop(self.bump()),
            }
        }
        parts
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Name | Class::Variable) => return name(self.bump(), line),
            Some(Class::Declared) => return declared(self.bump(), line),
            Some(Class::Text) => string(self.bump()),
            Some(Class::Quote) => Node::Merge(self.pieces()),
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = self.expression(PREFIX);
                return prefixed(op, inner, line, self.line);
            }
            Some(Class::Type) => {
                let of = self.bump();
                while self.accept(Class::Modifier) {}
                let at = self.here();
                let word = (self.class() == Some(Class::Declared)).then(|| self.bump());
                return typed(of, word, line, at);
            }
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            Some(Class::Open(bracket)) => Node::Merge(self.items(bracket)),
            Some(Class::Keyword) => return self.keyed(line),
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }

    /// A value that begins with a word.
    fn keyed(&mut self, line: u32) -> Expr {
        let word = self.word();
        self.bump();
        match word.as_slice() {
            b"function" | b"fn" => {
                self.accept(Class::Modifier);
                self.routine(None, line)
            }
            b"match" => {
                let of = self.test();
                let arms = self.arms();
                matched(of, arms, line, self.line)
            }
            b"new" => self.instance(line),
            b"yield" => {
                let mut items = Vec::new();
                if self.starts() {
                    items.push(self.expression(VALUE));
                }
                if self.accept(Class::Arrow) && self.starts() {
                    items.push(self.expression(VALUE));
                }
                self.expr(Node::Merge(items), line)
            }
            _ => {
                let value = self.starts().then(|| self.expression(VALUE));
                if word.as_slice() == b"throw" { thrown(value, line, self.line) } else { included(value, line, self.line) }
            }
        }
    }

    /// `{ a, b => c, default => d }`
    fn arms(&mut self) -> Vec<Arm> {
        let (mut arms, mut tests) = (Vec::new(), Vec::new());
        if !self.accept(Class::Open(Bracket::Arms)) {
            return arms;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                tests.push(self.expression(VALUE));
            } else if self.accept(Class::Arrow) {
                let line = self.here();
                let value = if self.starts() { self.expression(VALUE) } else { Expr::nothing(line, line) };
                arms.push(Arm { tests: std::mem::take(&mut tests), value });
            } else {
                self.at += 1;
            }
        }
        self.accept(Class::Close(Bracket::Arms));
        arms
    }

    /// What `new` makes.
    fn instance(&mut self, line: u32) -> Expr {
        while self.accept(Class::Modifier) || self.attributes().is_some() {}
        if self.accept_word(b"class") {
            let args = self.items(Bracket::Call);
            let bases = self.bases();
            let body = self.block(Bracket::Members).unwrap_or_default();
            return self.expr(Expr::nested(args, bases, body, line, self.line), line);
        }
        let at = self.here();
        let is_variable = self.class() == Some(Class::Variable);
        let mut of = match self.class() {
            Some(Class::Name | Class::Variable) => name(self.bump(), at),
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                Expr::list(items, false, at, self.line)
            }
            _ => return Expr::nothing(line, line),
        };
        loop {
            match self.class() {
                Some(Class::Dot) => of = self.step(of),
                Some(Class::Open(Bracket::Index)) => {
                    let inner = self.items(Bracket::Index);
                    of = self.expr(Node::Index(Box::new(of), inner), at);
                }
                _ => break,
            }
        }
        let args = self.items(Bracket::Call);
        made(callee(of, is_variable), args, line, self.line)
    }
}
