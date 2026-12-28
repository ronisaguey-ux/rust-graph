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
    argument, assign, branches, callee, declared, handler, header, hooked, imported, included, infix, is_shown, item, keyword, made, matched, member,
    name, namespace, parameter, prefixed, property, reference, routine, string, thrown, traits, typed, walked, Arm, Code, Hook, Key,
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
    toks: Vec<(Token, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_php(&mut self) {
        let (mut toks, mut line) = (Vec::new(), 1);
        for token in cut(self.src) {
            if !matches!(token.class, Class::Blank | Class::Comment | Class::Tag | Class::Markup) {
                toks.push((token, line));
            }
            line += self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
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
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|(token, _)| token.class)
    }

    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |(token, _)| &self.src[token.start..token.end])
    }

    /// The keyword that comes next, if one does.
    fn word(&self) -> Vec<u8> {
        if self.class() == Some(Class::Keyword) { keyword(self.text()) } else { Vec::new() }
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line)| *line)
    }

    fn bump(&mut self) -> &'a [u8] {
        let text = self.text();
        if let Some((_, line)) = self.toks.get(self.at) {
            self.line = line + text.iter().filter(|byte| **byte == b'\n').count() as u32;
            self.at += 1;
        }
        text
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
        self.word() == word && self.accept(Class::Keyword)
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
                let item = || self.toks.get(self.at + 1).is_some_and(|(token, _)| token.class == Class::Item);
                let clause = matches!(word.as_slice(), b"else" | b"elseif" | b"as" | b"catch" | b"finally" | b"extends" | b"default");
                !clause && !word.starts_with(b"end") && (word != b"case" || item())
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
            if colon && (word.starts_with(b"end") || word.starts_with(b"else")) {
                break;
            }
            if self.class() == Some(Class::Modifier) {
                modifiers.push(self.bump());
            } else if self.begins() {
                let item = self.statement();
                let shown = matches!(item.node, Node::Routine(_)) && is_shown(&modifiers);
                items.push(Expr { shown: shown || item.shown, ..item });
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

    /// `#[A(b)]`
    fn attributes(&mut self) -> Option<Expr> {
        let line = self.here();
        self.opens(Bracket::Attribute).then(|| {
            let items = self.items(Bracket::Attribute);
            Expr::list(items, false, line, self.line)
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
        let class = |at: usize| self.toks.get(at).map(|(token, _)| token.class);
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
        while self.accept(Class::Modifier) {}
        let code = self.code();
        routine(name, params, code, line, self.line)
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
                if self.class() == Some(Class::End) || self.word() == b"as" {
                    parts.push(Vec::new());
                }
                if self.attributes().is_none() {
                    self.at += 1;
                }
                continue;
            };
            parts.last_mut().expect("there is a first part").push(found);
        }
