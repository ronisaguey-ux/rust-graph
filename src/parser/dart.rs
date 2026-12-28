//! Dart from tokens: statements, and one expression parser over the precedence
//! table of the language.
//!
//! `dart_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `dart_record.rs`;
//! `src/deep_facts/dart.rs` builds the same tree off the CST.

use super::d_tree::{name, Expr, Node, Try};
use super::dart_record::Writer;
use super::dart_tree::{
    annotation, assign, call, cascade, closure, collected, declared, directive, handler, header, interpolated, item, kind, label, looped,
    matched, member, reference, routine, switched, thrown, typed, Code, Step,
};
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::dart_scan::Level;
use crate::lexer::dart_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const PAIR: u8 = 1;
const VALUE: u8 = 2;
const CASCADE: u8 = 3;
const CHOICE: u8 = 4;
const PREFIX: u8 = 16;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Match => 0,
        Level::Null => 5,
        Level::Either => 6,
        Level::Both => 7,
        Level::Equal => 8,
        Level::Compare => 9,
        Level::Or => 10,
        Level::Xor => 11,
        Level::And => 12,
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
    pub(super) fn run_dart(&mut self) {
        let (mut toks, mut line) = (Vec::new(), 1);
        for token in cut(self.src) {
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line));
            }
            line += self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
        }
        let mut reader = Reader { src: self.src, toks, at: 0, depth: 0, line: 1 };
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            items.append(&mut reader.lines());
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
        self.class() == Some(Class::Keyword) && self.text() == word && self.accept(Class::Keyword)
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => self.text() == b"throw",
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::List | Bracket::Table | Bracket::Params),
            Some(Class::Name | Class::Key | Class::Constant | Class::Text | Class::Broken | Class::Quote | Class::Prefix) => true,
            Some(Class::Type | Class::Declared | Class::Select) => true,
            _ => false,
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                let clause = matches!(
                    self.text(),
                    b"else" | b"catch" | b"finally" | b"case" | b"default" | b"extends" | b"implements" | b"with" | b"on" | b"="
                );
                !clause && !self.catches()
            }
            Some(Class::Directive | Class::Routine | Class::Item | Class::Open(Bracket::Block)) => true,
            _ => self.starts(),
        }
    }

    /// True for `on A`.
    fn catches(&self) -> bool {
        self.text().strip_prefix(b"on").is_some_and(|rest| rest.first().is_some_and(|byte| !byte.is_ascii_alphanumeric()))
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if let Some(label) = self.label().or_else(|| self.annotation()) {
                items.push(label);
            } else if self.begins() {
                items.push(self.statement());
            } else {
                self.at += 1;
            }
        }
        items
    }

    /// The statements in the bracket that opens here, if it does.
    fn block(&mut self, bracket: Bracket) -> Option<Vec<Expr>> {
        self.accept(Class::Open(bracket)).then(|| {
            let items = self.lines();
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

    fn label(&mut self) -> Option<Expr> {
        let line = self.here();
        let value = if self.accept_word(b"case") {
            self.starts().then(|| self.expression(ANY))
        } else if self.accept_word(b"default") {
            None
        } else {
            return None;
        };
        self.accept(Class::Colon);
        Some(label(value, line, self.line))
    }

    fn annotation(&mut self) -> Option<Expr> {
        let (line, text) = (self.here(), self.text());
        self.accept(Class::Annotation).then(|| {
            let args = self.opens(Bracket::Given).then(|| self.items(Bracket::Given));
            annotation(text, args, line, self.line)
        })
    }

    /// What a clause holds: a block or one statement.
    fn body(&mut self) -> Expr {
        let line = self.line;
        while self.accept(Class::Modifier) || self.accept(Class::Label) || self.label().or_else(|| self.annotation()).is_some() {}
        if self.accept(Class::End) || !self.begins() {
            return Expr::nothing(line, self.line);
        }
        self.statement()
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let class = |at: usize| self.toks.get(at).map(|(token, _)| token.class);
        let runs = match class(self.at) {
            Some(Class::Routine) => true,
            Some(Class::Type) => {
                let next = self.at + 1;
                class(next + usize::from(class(next) == Some(Class::Modifier))) == Some(Class::Routine)
            }
            _ => false,
        };
        let found = match self.class() {
            _ if runs => self.routine(line),
            Some(Class::Open(Bracket::Block)) => self.braced(),
            Some(Class::Directive) => {
                let node = directive(self.bump());
                self.expr(node, line)
            }
            Some(Class::Item) => self.item(line),
            Some(Class::Keyword) if !self.starts() => self.keyword(line),
            _ => {
                let items = self.listed();
                Expr::list(items, true, line, self.line)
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

    /// `of get name(params) async : before { ... }`
    fn routine(&mut self, line: u32) -> Expr {
        let of = if self.class() == Some(Class::Type) { self.bump() } else { b"" };
        self.accept(Class::Modifier);
        let name = self.bump();
        while self.accept(Class::Modifier) {}
        let params = self.items(Bracket::Params);
        while self.accept(Class::Modifier) {}
        let before = if self.accept(Class::Colon) { self.listed() } else { Vec::new() };
        let code = self.code(Bracket::Block, ANY);
        routine(of, name, params, before, code, line, self.line)
    }

    /// What a function does: a block, or the value after `=>`.
    fn code(&mut self, bracket: Bracket, least: u8) -> Option<Code> {
        if self.class() != Some(Class::Arrow) {
            return self.block(bracket).map(Code::Block);
        }
        let other = self.bump() == b"=";
        self.starts().then(|| self.expression(least)).map(|value| if other { Code::Other(value) } else { Code::Value(value) })
    }

    /// `a.named(b)` in an `enum`
    fn item(&mut self, line: u32) -> Expr {
        let name = self.bump();
        let mut named = None;
        loop {
            match self.class() {
                Some(Class::Postfix) => {
                    self.bump();
                }
                Some(Class::Dot) => {
                    self.bump();
                    named = (self.class() == Some(Class::Name)).then(|| self.bump());
                }
                _ => break,
            }
        }
        let args = self.opens(Bracket::Call).then(|| self.items(Bracket::Call));
        item(name, named, args, line, self.line)
    }

    /// What stands in a bracket, from its opening token on, with the items
    /// between each `;` or `in` apart, and whether there is an `in`.
    fn parts(&mut self, bracket: Bracket) -> (bool, Vec<Vec<Expr>>) {
        let (mut walks, mut parts) = (false, vec![Vec::new()]);
        if !self.accept(Class::Open(bracket)) {
            return (walks, parts);
        }
        loop {
            match self.class() {
                None | Some(Class::Close(_)) => break,
                // `{a, b}` among parameters
                Some(Class::Open(Bracket::Named)) => {
                    let items = self.items(Bracket::Named);
                    parts.last_mut().expect("there is a first part").extend(items);
                    continue;
                }
                Some(class @ (Class::End | Class::Colon)) => {
                    walks |= class == Class::Colon;
                    parts.push(Vec::new());
                }
                _ => {
                    if let Some(item) = self.annotation().or_else(|| self.element()) {
                        parts.last_mut().expect("there is a first part").push(item);
                        continue;
                    }
                }
            }
            self.at += 1;
        }
        self.accept(Class::Close(bracket));
        (walks, parts)
    }

    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.parts(bracket).1.into_iter().flatten().collect()
    }

    /// A value in a bracket, or an `if` or a `for` that has some.
    fn element(&mut self) -> Option<Expr> {
        let line = self.here();
        if self.class() != Some(Class::Keyword) || self.starts() {
            return self.starts().then(|| self.expression(ANY));
        }
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let nothing = Expr::nothing(line, line);
        let node = if self.accept_word(b"if") {
            let test = self.test();
            let mut arms = vec![(Some(test), self.element().unwrap_or(nothing))];
            if self.accept_word(b"else") {
                arms.push((None, self.element().unwrap_or_else(|| Expr::nothing(line, line))));
            }
            Some(Node::Branch(arms))
        } else if matches!(self.text(), [b'f', b'o', b'r'] | [b'a', b'w', ..]) {
            self.bump();
            let (walks, head) = self.parts(Bracket::Head);
            let value = self.element().unwrap_or(nothing);
            Some(collected(walks, head, value, line))
        } else {
            None
        };
        self.depth -= 1;
        node.map(|node| self.expr(node, line))
    }

    /// What an `if` or its like tests.
    fn test(&mut self) -> Expr {
        let line = self.here();
        let items = self.items(Bracket::Head);
        Expr::list(items, false, line, self.line)
    }

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let node = match word {
            b"if" => {
                let mut arms = Vec::new();
                loop {
                    let test = self.test();
                    arms.push((Some(test), self.body()));
                    if !self.accept_word(b"else") {
                        break;
                    }
                    if !self.accept_word(b"if") {
                        arms.push((None, self.body()));
                        break;
                    }
                }
                Node::Branch(arms)
            }
            b"while" => {
