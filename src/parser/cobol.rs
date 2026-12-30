//! COBOL off its tokens: `cobol_tokens.rs` says what each word is, and what is
//! built from them is in `cobol_tree.rs`. What it records is in
//! `cobol_record.rs`.

use super::cobol_record::Writer;
use super::cobol_tree::{function, level, literal, name, reference, word, At, Items, Part};
use super::d_tree::Expr;
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::cobol_tokens::{cut, Class, Token};
use std::collections::BTreeMap;

struct Reader<'a> {
    src: &'a [u8],
    joined: BTreeMap<usize, Vec<u8>>,
    toks: Vec<(Token, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

fn lines_in(text: &[u8]) -> u32 {
    text.iter().filter(|byte| **byte == b'\n').count() as u32
}

impl Parser<'_> {
    pub(super) fn run_cobol(&mut self) {
        let found = cut(self.src);
        let (mut toks, mut line) = (Vec::with_capacity(found.tokens.len() / 2), 1);
        for token in found.tokens {
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line));
            }
            line += lines_in(&self.src[token.start..token.end]);
        }
        let mut reader = Reader { src: self.src, joined: found.joined, toks, at: 0, depth: 0, line: 1 };
        let mut items = Items::default();
        while reader.at < reader.toks.len() {
            reader.item(&mut items);
        }
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, items.finish(line));
    }
}

impl Reader<'_> {
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|(token, _)| token.class)
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line)| *line)
    }

    /// What the next token says, also if it goes on in another line.
    fn bump(&mut self) -> &[u8] {
        let Some((token, line)) = self.toks.get(self.at).copied() else { return b"" };
        let text = &self.src[token.start..token.end];
        self.line = line + lines_in(text);
        self.at += 1;
        self.joined.get(&token.start).map_or(text, Vec::as_slice)
    }

    fn accept(&mut self, class: Class) -> bool {
        let found = self.class() == Some(class);
        if found {
            self.bump();
        }
        found
    }

    fn since(&self, line: u32) -> At {
        At { line, end: self.line }
    }

    fn item(&mut self, items: &mut Items) {
        let line = self.here();
        let Some(class) = self.class() else { return };
        if self.is_statement() {
            let item = self.statement();
            return items.push(item);
        }
        match class {
            Class::Section | Class::Paragraph => {
                let unit = name(self.bump());
                let parts = self.sentence();
                let at = self.since(line);
                match class {
                    Class::Section => items.section(unit, parts, at),
                    _ => items.paragraph(unit, at),
                }
            }
            Class::Program => {
                self.bump();
                self.accept(Class::Period);
                let parts = self.sentence();
                items.program(parts, self.since(line));
            }
            Class::End => {
                self.bump();
                let parts = self.sentence();
                items.end(parts, self.since(line));
            }
            Class::Division => {
                let div = word(self.bump());
                let parts = self.sentence();
                items.division(&div, parts, self.since(line));
            }
            Class::Level => {
                let lvl = level(self.bump());
                let parts = self.sentence();
                items.data(lvl, parts, self.since(line));
            }
            Class::Entry => {
                let head = word(self.bump());
                let parts = self.sentence();
                items.entry(&head, parts, self.since(line));
            }
            Class::Heading => {
                let head = word(self.bump());
                let parts = self.sentence();
                items.heading(&head, parts, self.since(line));
            }
            _ => {
                self.bump();
                items.other(Vec::new(), self.since(line));
            }
        }
    }

    /// The operands up to the period, and it.
    fn sentence(&mut self) -> Vec<Part> {
        let parts = self.parts();
        self.accept(Class::Period);
        parts
    }

    fn is_statement(&self) -> bool {
        matches!(
            self.class(),
            Some(
                Class::Verb
                    | Class::Phrased
                    | Class::If
                    | Class::Evaluate
                    | Class::Search
                    | Class::Perform
                    | Class::Loop
                    | Class::Exec
                    | Class::Copy
            )
        )
    }

    /// The operands that follow each other.
    fn parts(&mut self) -> Vec<Part> {
        let mut parts = Vec::new();
        while let Some(class) = self.class() {
            let line = self.here();
            match class {
                Class::Name => parts.push(Part::Value(self.reference())),
                Class::Function => {
                    let called = name(self.bump());
                    let groups = self.groups();
                    parts.push(Part::Value(function(called, groups, line, self.line)));
                }
                Class::Word => parts.push(Part::Word(word(self.bump()))),
                Class::Operator => parts.push(Part::Mark(word(self.bump()))),
                Class::Constant => {
                    self.bump();
                    parts.push(Part::Value(Expr::nothing(line, self.line)));
                }
                Class::Text | Class::Broken => {
                    let text = literal(self.bump());
                    parts.push(Part::Value(Expr::new(text, line, self.line)));
                }
                Class::Picture | Class::Pseudo => {
                    self.bump();
                }
                Class::Open => {
                    let group = self.group();
                    parts.push(Part::Group(group, line, self.line));
                }
                Class::Copy => parts.push(Part::Copy(self.copy())),
                _ => break,
            }
        }
        parts
    }

    fn reference(&mut self) -> Expr {
        let line = self.here();
        let mut names = vec![name(self.bump())];
        while self.accept(Class::Of) {
            names.push(name(self.bump()));
        }
        let groups = self.groups();
        reference(&names, groups, line, self.line)
    }

    fn groups(&mut self) -> Vec<Vec<Part>> {
        let mut groups = Vec::new();
        while self.class() == Some(Class::Open) {
            groups.push(self.group());
        }
        groups
    }

    fn group(&mut self) -> Vec<Part> {
        self.bump();
        if self.depth >= MAX_DEPTH {
            return Vec::new();
        }
        self.depth += 1;
        let parts = self.parts();
        self.depth -= 1;
        self.accept(Class::Close);
        parts
    }

    /// `COPY a REPLACING ==b== BY ==c==.`
    fn copy(&mut self) -> Expr {
        let line = self.here();
        let copies = word(self.bump()) == "COPY";
        let text = if copies && matches!(self.class(), Some(Class::Name | Class::Text)) { self.bump().to_vec() } else { Vec::new() };
        while !matches!(self.class(), None | Some(Class::CopyEnd | Class::Copy | Class::Period)) && !self.is_statement() && self.is_part() {
            self.bump();
        }
        self.accept(Class::CopyEnd);
        self.since(line).copied(&text)
    }

    fn is_part(&self) -> bool {
        matches!(
            self.class(),
            Some(
                Class::Name
                    | Class::Function
                    | Class::Of
                    | Class::Word
                    | Class::Operator
                    | Class::Constant
                    | Class::Text
                    | Class::Broken
                    | Class::Picture
                    | Class::Pseudo
                    | Class::Open
                    | Class::Close
            )
        )
    }

    fn statements(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.is_statement() {
            items.push(self.statement());
        }
        items
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, self.line);
        }
        self.depth += 1;
        let done = match self.class() {
            Some(Class::Copy) => self.copy(),
            Some(class) => {
                let verb = word(self.bump());
                self.of(class, &verb, line)
            }
            None => Expr::nothing(line, line),
        };
        self.depth -= 1;
        done
    }

    /// What follows the first word of a statement.
    fn of(&mut self, class: Class, verb: &str, line: u32) -> Expr {
        let parts = self.parts();
        match class {
            Class::Phrased => {
                let phrases = self.phrases();
                self.accept(Class::EndPhrased);
                self.since(line).statement(verb, parts, phrases)
            }
            Class::If => {
                self.accept(Class::Then);
                let then = self.statements();
                let other = self.accept(Class::Else).then(|| self.statements());
                self.accept(Class::EndIf);
                let at = self.since(line);
                at.chosen(parts, at.body(then), other.map(|other| at.body(other)))
            }
            Class::Evaluate | Class::Search => {
                let missing = self.phrases();
                let mut whens = Vec::new();
                while self.class() == Some(Class::When) {
                    let line = self.here();
                    self.bump();
                    let (test, items) = (self.parts(), self.statements());
                    whens.push((self.since(line), test, items));
                }
                self.accept(if class == Class::Search { Class::EndSearch } else { Class::EndEvaluate });
                self.since(line).selected(parts, whens, missing)
            }
            Class::Perform => {
                self.accept(Class::EndVerb);
                self.since(line).performed(parts)
            }
            Class::Loop => {
                let body = self.statements();
                self.accept(Class::EndLoop);
                let at = self.since(line);
                at.looped(parts, at.body(body))
            }
            Class::Exec => {
                self.accept(Class::EndExec);
                self.since(line).executed(parts)
            }
            _ => {
                self.accept(Class::EndVerb);
                self.since(line).statement(verb, parts, Vec::new())
            }
        }
    }

    /// `AT END ... NOT AT END ...`
    fn phrases(&mut self) -> Vec<Expr> {
        let mut phrases = Vec::new();
        while self.class() == Some(Class::Phrase) {
            let line = self.here();
            self.bump();
            let (parts, items) = (self.parts(), self.statements());
            phrases.push(self.since(line).phrase(parts, items));
        }
        phrases
    }
}
