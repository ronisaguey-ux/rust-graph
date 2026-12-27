//! MATLAB and Octave from tokens: statements, and one expression parser over the
//! precedence table of the Octave manual.
//!
//! `matlab_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `matlab_record.rs`;
//! `src/deep_facts/matlab.rs` builds the same tree off the CST.

use super::d_tree::{Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::matlab_record::Writer;
use super::matlab_tree::{base, call, class, closure, command, element, field, handle, marked, members, named, routine};
use super::Parser;
use crate::lexer::matlab_scan::{is_end, Level};
use crate::lexer::matlab_tokens::{cut, Bracket, Class, Token};

/// How tightly an operator before a value holds, among the levels of `power`.
const PREFIX: u8 = 9;

/// How tightly an operator holds its sides. An assignment holds loosest.
fn power(level: Level) -> u8 {
    match level {
        Level::Either => 1,
        Level::Both => 2,
        Level::Or => 3,
        Level::And => 4,
        Level::Compare => 5,
        Level::Range => 6,
        Level::Plus => 7,
        Level::Times => 8,
        Level::Power => 10,
    }
}

struct Reader<'a> {
    src: &'a [u8],
    toks: Vec<(Token, u32)>,
    at: usize,
    depth: u32,
    /// The last line read, without those that only end a statement.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_matlab(&mut self) {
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
            if reader.class() == Some(Class::Header) {
                items.push(reader.statement());
            } else {
                reader.at += 1;
            }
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

    fn accept_word(&mut self, words: &[&[u8]]) -> Option<&'a [u8]> {
        (self.class() == Some(Class::Keyword) && words.contains(&self.text())).then(|| self.bump())
    }

    fn take(&mut self, class: Class) -> Option<&'a [u8]> {
        (self.class() == Some(class)).then(|| self.bump())
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        matches!(
            self.class(),
            Some(
                Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Handle | Class::Inherited | Class::Prefix | Class::Closure
                    | Class::Open(Bracket::Group | Bracket::Matrix | Bracket::Cell)
            )
        )
    }

    /// The value that stands here, if there is one.
    fn valued(&mut self) -> Option<Expr> {
        self.starts().then(|| self.expression(0))
    }

    fn value(&mut self) -> Expr {
        let line = self.here();
        self.valued().unwrap_or_else(|| Expr::nothing(line, line))
    }

    /// `= value`
    fn given(&mut self, class: Class) -> Option<Expr> {
        self.accept(class).then(|| self.valued()).flatten()
    }

    /// The statements up to the word that ends or continues the block, which is
    /// left standing. Only the file holds functions without an `end`.
    fn lines(&mut self) -> Vec<Expr> {
        self.lines_or(|_| None)
    }

    /// The same, but `other` is asked first.
    fn lines_or(&mut self, other: impl Fn(&mut Self) -> Option<Expr>) -> Vec<Expr> {
        let mut items = Vec::new();
        while let Some(class) = self.class() {
            if let Some(item) = other(self) {
                items.push(item);
                continue;
            }
            match class {
                Class::Header | Class::Close(_) => break,
                Class::Keyword if is_end(self.text()) => break,
                Class::Keyword if matches!(self.text(), b"else" | b"elseif" | b"case" | b"otherwise" | b"catch" | b"until" | b"unwind_protect_cleanup") => break,
                Class::Keyword | Class::Members | Class::Command => items.push(self.statement()),
                // `break`, which records nothing but ends where it stands.
                Class::Jump => drop(self.bump()),
                _ if self.starts() => items.push(self.statement()),
                _ => self.at += 1,
            }
        }
        items
    }

    fn block(&mut self) -> Expr {
        let line = self.here();
        let items = self.lines();
        Expr::body(items, line, self.line)
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let found = match self.class() {
            Some(Class::Keyword) => self.keyword(line),
            Some(Class::Header) => {
                self.bump();
                self.routine(line)
            }
            Some(Class::Members) => self.members(line),
            Some(Class::Command) => {
                let name = self.bump();
                self.accept(Class::Argument);
                command(name, line)
            }
            _ => self.expression(0),
        };
        self.depth -= 1;
        found
    }
