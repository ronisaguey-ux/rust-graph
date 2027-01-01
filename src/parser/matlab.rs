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
        let raw = cut(self.src);
        let (mut toks, mut line) = (Vec::with_capacity(raw.len() / 2), 1);
        for token in raw {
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
        if let Some((token, line)) = self.toks.get(self.at) {
            let extra = match token.class {
                Class::Name | Class::Key | Class::Constant | Class::Keyword | Class::Header | Class::Members
                | Class::Jump | Class::Open(_) | Class::Close(_) | Class::Comma | Class::Semicolon | Class::Pair
                | Class::Assign | Class::Infix(_) | Class::Prefix | Class::Postfix | Class::Dot | Class::Closure
                | Class::Command | Class::Type | Class::Inherits => 0,
                _ => text.iter().filter(|byte| **byte == b'\n').count() as u32,
            };
            self.line = line + extra;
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

    fn keyword(&mut self, line: u32) -> Expr {
        let node = match self.bump() {
            b"function" => return self.routine(line),
            b"classdef" => return self.type_of(line),
            b"if" => {
                let mut arms = vec![(Some(self.value()), self.block())];
                while let Some(word) = self.accept_word(&[b"elseif", b"else"]) {
                    let test = (word == b"elseif").then(|| self.value());
                    arms.push((test, self.block()));
                }
                self.accept_word(&[b"end", b"endif"]);
                Node::Branch(arms)
            }
            b"switch" => {
                let mut items = vec![self.value(), self.block()];
                let mut arms = Vec::new();
                while let Some(word) = self.accept_word(&[b"case", b"otherwise"]) {
                    let test = (word == b"case").then(|| self.value());
                    arms.push((test, self.block()));
                }
                self.accept_word(&[b"end", b"endswitch"]);
                items.push(self.expr(Node::Branch(arms), line));
                Node::Body(items)
            }
            b"while" => {
                let (test, body) = (self.value(), self.block());
                self.accept_word(&[b"end", b"endwhile"]);
                Node::While(Box::new(test), Box::new(body))
            }
            b"for" | b"parfor" => {
                let (head, body) = (self.value(), self.block());
                self.accept_word(&[b"end", b"endfor", b"endparfor"]);
                let turn = Node::While(Box::new(Expr::nothing(line, line)), Box::new(body));
                Node::Body(vec![head, self.expr(turn, line)])
            }
            b"do" => {
                let body = self.block();
                let test = self.accept_word(&[b"until"]).map(|_| self.value());
                Expr::repeated(body, test, line)
            }
            b"try" => {
                let (body, mut handlers) = (self.block(), Vec::new());
                while self.accept_word(&[b"catch"]).is_some() {
                    let name = self.take(Class::Declared).map(|name| String::from_utf8_lossy(name).into_owned());
                    handlers.push((name, self.block()));
                }
                self.accept_word(&[b"end", b"end_try_catch"]);
                Node::Try(Box::new(Try { body, handlers, last: None }))
            }
            b"unwind_protect" => {
                let mut items = vec![self.block()];
                while self.accept_word(&[b"unwind_protect_cleanup"]).is_some() {
                    items.push(self.block());
                }
                self.accept_word(&[b"end", b"end_unwind_protect"]);
                Node::Body(items)
            }
            b"spmd" => {
                let body = self.block();
                self.accept_word(&[b"end", b"endspmd"]);
                return body;
            }
            b"return" => Node::Return(None),
            // `global a b = 1`
            _ => {
                let mut names = Vec::new();
                while let Some(item) = self.field(Class::Assign) {
                    names.push(item);
                }
                Node::Body(names)
            }
        };
        self.expr(node, line)
    }

    /// `a = b`, where `a` is declared.
    fn field(&mut self, equals: Class) -> Option<Expr> {
        let line = self.here();
        let name = self.take(Class::Declared)?;
        self.accept(Class::Attribute);
        let value = self.given(equals);
        Some(field(name, value, line))
    }

    /// `[a, b] = c (d) e end`, after the `function`.
    fn routine(&mut self, line: u32) -> Expr {
        let outputs = match self.class() {
            Some(Class::Declared) => self.declared(),
            Some(Class::Open(Bracket::Outputs)) => self.parameters(Bracket::Outputs),
            _ => Vec::new(),
        };
        self.accept(Class::Assign);
        let name = self.take(Class::Routine);
        let params = self.parameters(Bracket::Params);
        let body = self.block();
        self.accept_word(&[b"end", b"endfunction"]);
        routine(outputs, name, params, body, line, self.line)
    }

    fn declared(&mut self) -> Vec<Expr> {
        let line = self.here();
        self.take(Class::Declared).map(|name| field(name, None, line)).into_iter().collect()
    }

    /// `(a, b = c, ~)`
    fn parameters(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut names = Vec::new();
        if self.accept(Class::Open(bracket)) {
            while !matches!(self.class(), None | Some(Class::Close(_))) {
                match self.field(Class::Pair) {
                    Some(name) => names.push(name),
                    None => self.at += 1,
                }
            }
            self.accept(Class::Close(bracket));
        }
        names
    }

    /// `a < b & c d end`, after the `classdef`.
    fn type_of(&mut self, line: u32) -> Expr {
        self.accept(Class::Attribute);
        let (name, mut bases) = (self.take(Class::Type), Vec::new());
        while matches!(self.class(), Some(Class::Base | Class::Inherits)) {
            let line = self.here();
            let inherits = self.class() == Some(Class::Inherits);
            let text = self.bump();
            if !inherits {
                bases.push(base(text, line));
            }
        }
        let body = self.block();
        self.accept_word(&[b"end", b"endclassdef"]);
        class(name, bases, body, line, self.line)
    }

    /// `methods (a) b end`
    fn members(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let attributes = self.take(Class::Attribute).unwrap_or_default();
        let items = self.lines_or(|reader| reader.field(Class::Assign));
        self.accept_word(&[b"end", b"endproperties", b"endmethods", b"endevents", b"endenumeration", b"endarguments"]);
        members(word, attributes, items, line, self.line)
    }

    /// The items in a bracket, from its opening token on.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        self.accept(Class::Open(bracket));
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            if let Some(key) = self.take(Class::Key) {
                let value = self.given(Class::Pair).unwrap_or_else(|| Expr::nothing(line, line));
                items.push(Expr::pair(field(key, None, line), value));
            } else if self.starts() {
                items.push(self.expression(0));
            } else {
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        items
    }

    fn expression(&mut self, least: u8) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let mut left = self.operand();
        while let Some(class) = self.class() {
            left = match class {
                Class::Assign if least == 0 => {
                    let op = self.bump();
                    if self.starts() { Expr::assign(op, left, self.expression(0)) } else { left }
                }
                Class::Infix(level) if power(level) >= least => {
                    self.bump();
                    if self.starts() { Expr::infix(left, self.expression(power(level) + 1)) } else { left }
                }
                Class::Postfix => {
                    let line = left.line;
                    marked(self.bump(), left, line, self.line)
                }
                Class::Dot => {
                    self.bump();
                    let at = self.here();
                    match self.take(Class::Name) {
                        Some(name) => Expr::member(left, name, at),
                        None => left,
                    }
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    call(left, args, self.line)
                }
                Class::Open(bracket @ (Bracket::Element | Bracket::Field)) => {
                    let inner = self.items(bracket);
                    element(left, inner, self.line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        match self.class() {
            Some(Class::Name) => named(self.bump(), line),
            Some(Class::Handle | Class::Inherited) => handle(self.bump(), line),
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = if self.starts() { self.expression(PREFIX) } else { Expr::nothing(line, line) };
                marked(op, inner, line, self.line)
            }
            Some(Class::Closure) => {
                self.bump();
                let params = self.parameters(Bracket::Params);
                let value = self.valued();
                closure(params, value, line, self.line)
            }
            Some(Class::Open(bracket)) => {
                let items = self.items(bracket);
                Expr::list(items, false, line, self.line)
            }
            _ => {
                self.bump();
                Expr::nothing(line, self.line)
            }
        }
    }
}
