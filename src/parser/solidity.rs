//! Solidity from tokens: statements, and one expression parser over the
//! precedence table of the Solidity documentation.
//!
//! `solidity_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `solidity_record.rs`;
//! `src/deep_facts/solidity.rs` builds the same tree off the CST.

use super::d_tree::{name, Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::solidity_record::Writer;
use super::solidity_tree::{call, contained, declaration, import, listed, prefixed, tried, using, Signature};
use super::Parser;
use crate::lexer::solidity_scan::Level;
use crate::lexer::solidity_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const PAIR: u8 = 0;
const VALUE: u8 = 1;
const CHOICE: u8 = 2;
const PREFIX: u8 = 14;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Either => 3,
        Level::Both => 4,
        Level::Equals => 5,
        Level::Compare => 6,
        Level::Or => 7,
        Level::Xor => 8,
        Level::And => 9,
        Level::Shift => 10,
        Level::Plus => 11,
        Level::Times => 12,
        Level::Power => 13,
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
    pub(super) fn run_solidity(&mut self) {
        let raw = cut(self.src);
        let (mut toks, mut line) = (Vec::with_capacity(raw.len()), 1);
        for token in raw {
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line));
            }
            if matches!(
                token.class,
                Class::Blank | Class::Comment | Class::Text | Class::Pragma | Class::Import | Class::Using | Class::Type
            ) {
                line += self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
            }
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
        if let Some((token, line)) = self.toks.get(self.at) {
            let nl = if matches!(token.class, Class::Text | Class::Pragma | Class::Import | Class::Using | Class::Type) {
                text.iter().filter(|byte| **byte == b'\n').count() as u32
            } else {
                0
            };
            self.line = line + nl;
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

    fn accept_word(&mut self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text() == word && self.accept(Class::Keyword)
    }

    fn take(&mut self, class: Class) -> Option<&'a [u8]> {
        (self.class() == Some(class)).then(|| self.bump())
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::Array | Bracket::Fields),
            Some(Class::Name | Class::Key | Class::Constant | Class::Text | Class::Broken | Class::Prefix) => true,
            class => matches!(class, Some(Class::Type | Class::Declared)),
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => !matches!(self.text(), b"else" | b"catch" | b"case" | b"default" | b"is" | b"returns"),
            Some(Class::Pragma | Class::Import | Class::Using | Class::Routine | Class::Open(Bracket::Block)) => true,
            _ => self.starts(),
        }
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.begins() {
                items.push(self.statement());
            } else {
                self.at += 1;
            }
        }
        items
    }

    /// The statements in the bracket that opens here, if it does.
    fn block(&mut self, bracket: Bracket) -> Option<Expr> {
        let line = self.here();
        self.accept(Class::Open(bracket)).then(|| {
            let items = self.lines();
            self.accept(Class::Close(bracket));
            Expr::body(items, line, self.line)
        })
    }

    /// What a clause holds: a block or one statement.
    fn body(&mut self) -> Expr {
        let line = self.line;
        while self.accept(Class::Attribute) {}
        if self.accept(Class::Semicolon) || !self.begins() {
            return Expr::nothing(line, self.line);
        }
        let body = self.statement();
        self.accept(Class::Semicolon);
        body
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let found = match self.class() {
            Some(Class::Open(Bracket::Block)) => self.block(Bracket::Block).unwrap_or_else(|| Expr::nothing(line, line)),
            Some(Class::Keyword) if matches!(self.text(), b"function" | b"modifier") => {
                self.bump();
                self.routine(line)
            }
            Some(Class::Routine) => self.routine(line),
            Some(Class::Keyword) => {
                let node = self.keyword(line);
                self.expr(node, line)
            }
            Some(Class::Pragma) => {
                self.bump();
                Expr::nothing(line, self.line)
            }
            Some(Class::Import) => {
                let node = import(self.bump());
                self.expr(node, line)
            }
            Some(Class::Using) => {
                let node = using(self.bump(), line);
                self.expr(node, line)
            }
            _ => {
                let items = self.list();
                listed(items, line, self.line)
            }
        };
        self.depth -= 1;
        found
    }

    /// `a, b`
    fn list(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.starts() {
            items.push(self.expression(PAIR));
            if !self.accept(Class::Comma) {
                break;
            }
        }
        items
    }

    /// A value, if one stands here.
    fn valued(&mut self) -> Option<Expr> {
        self.starts().then(|| self.expression(PAIR))
    }

    /// What stands in a bracket, from its opening token on, with the items
    /// between each `;` apart.
    fn parts(&mut self, bracket: Bracket) -> Vec<Vec<Expr>> {
        let mut parts = vec![Vec::new()];
        if !self.accept(Class::Open(bracket)) {
            return parts;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                let item = self.expression(PAIR);
                parts.last_mut().expect("there is a first part").push(item);
            } else {
                if self.class() == Some(Class::Semicolon) {
                    parts.push(Vec::new());
                }
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        parts
    }

    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.parts(bracket).into_iter().flatten().collect()
    }

    /// What an `if` or its like tests. In Yul it stands without brackets.
    fn test(&mut self) -> Expr {
        let line = self.here();
        if self.class() != Some(Class::Open(Bracket::Head)) {
            return self.valued().unwrap_or_else(|| Expr::nothing(line, line));
        }
        let items = self.items(Bracket::Head);
        Expr::list(items, false, line, self.line)
    }

    /// `if (a) b; else if (c) d; else e;`
    fn branches(&mut self) -> Node {
        let mut arms = Vec::new();
        loop {
            self.bump();
            let test = self.test();
            arms.push((Some(test), self.body()));
            if !self.accept_word(b"else") {
                break;
            }
            if self.class() != Some(Class::Keyword) || self.text() != b"if" {
                arms.push((None, self.body()));
                break;
            }
        }
        Node::Branch(arms)
    }

    fn keyword(&mut self, line: u32) -> Node {
        if self.text() == b"if" {
            return self.branches();
        }
        match self.bump() {
            b"while" => {
                let test = self.test();
                Node::While(Box::new(test), Box::new(self.body()))
            }
            b"do" => {
                let body = self.body();
                let test = self.accept_word(b"while").then(|| self.test());
                Expr::repeated(body, test, line)
            }
            b"for" => {
                if self.class() == Some(Class::Open(Bracket::Block)) {
                    let first = self.block(Bracket::Block);
                    let test = self.valued();
                    let step = self.block(Bracket::Block);
                    let head = [first, test, step].into_iter().map(|part| part.into_iter().collect()).collect();
                    let body = self.block(Bracket::Block).unwrap_or_else(|| Expr::nothing(line, line));
                    return Expr::counted(head, body, line);
                }
                let head = self.parts(Bracket::Head);
                Expr::counted(head, self.body(), line)
            }
            b"switch" => {
                let of = self.test();
                let mut cases = Vec::new();
                loop {
                    let at = self.here();
                    let value = if self.accept_word(b"case") {
                        self.valued().into_iter().collect()
                    } else if self.accept_word(b"default") {
                        Vec::new()
                    } else {
                        break;
                    };
                    cases.push(self.expr(Node::Case(value), at));
                    cases.extend(self.block(Bracket::Block));
                }
                let cases = Expr::body(cases, line, self.line);
                Expr::switched(of, cases, line, self.line)
            }
            b"try" => {
                let value = self.valued();
                let results = if self.accept_word(b"returns") { self.items(Bracket::Params) } else { Vec::new() };
                let body = self.block(Bracket::Block);
                let mut found = Try { body: tried(value, results, body, line, self.line), handlers: Vec::new(), last: None };
                while self.accept_word(b"catch") {
                    let at = self.line;
                    self.accept(Class::Attribute);
                    let mut names = Vec::new();
                    self.items(Bracket::Params).iter().for_each(|item| item.names(&mut names));
                    found.handlers.push((names.pop(), self.block(Bracket::Block).unwrap_or_else(|| Expr::nothing(at, at))));
                }
                Node::Try(Box::new(found))
            }
            b"return" => Node::Return(self.valued().map(Box::new)),
            word => self.header(word),
        }
    }

    /// `A is B(c), D { ... }`, after the `word` that says what it is.
    fn header(&mut self, word: &[u8]) -> Node {
        let name = self.take(Class::Declared);
        let (mut bases, mut body) = (Vec::new(), Vec::new());
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => drop(self.items(Bracket::Params)),
                Some(Class::Open(Bracket::Items)) => drop(self.items(Bracket::Items)),
                Some(Class::Attribute) => drop(self.bump()),
                Some(Class::Keyword) if self.accept_word(b"is") => bases.extend(self.list()),
                _ => break,
            }
        }
        if let Some(Expr { node: Node::Body(items), .. }) = self.block(Bracket::Members) {
            body = items;
        }
        match word {
            b"contract" | b"interface" | b"library" => contained(name, bases, body),
            _ => contained(name, Vec::new(), Vec::new()),
        }
    }

    /// `f(a) b(c) returns (d) { ... }`
    fn routine(&mut self, line: u32) -> Expr {
        let name = self.take(Class::Routine);
        let mut found = Signature::default();
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => found.params = self.items(Bracket::Params),
                Some(Class::Attribute) => found.attribute(self.bump()),
                Some(Class::Keyword) if self.accept_word(b"returns") => found.results = self.items(Bracket::Params),
                Some(Class::Arrow) => {
                    self.bump();
                    while matches!(self.class(), Some(Class::Declared | Class::Comma)) {
                        let at = self.here();
                        match self.take(Class::Declared) {
                            Some(name) => found.results.push(Expr::declared(name, at)),
                            None => self.at += 1,
                        }
                    }
                }
                _ if self.starts() => found.around.push(self.expression(PAIR)),
                _ => break,
            }
        }
        let body = self.block(Bracket::Block);
        found.define(name, body, line, self.line)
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
                Class::Pair if PAIR >= least => {
                    self.bump();
                    let right = self.expression(PAIR + 1);
                    Expr::pair(left, right)
                }
                Class::Assign if VALUE >= least => {
                    let op = self.bump();
                    let right = self.expression(VALUE);
                    Expr::assign(if op == b":=" { b"=" } else { op }, left, right)
                }
                Class::Choice if CHOICE >= least => {
                    self.bump();
                    let chosen = self.expression(PAIR);
                    self.accept(Class::Otherwise);
                    let other = self.expression(CHOICE);
                    Expr::choice(left, chosen, other)
                }
                Class::Infix(level) if power(level) >= least => {
                    self.bump();
                    let right = self.expression(power(level) + u8::from(level != Level::Power));
                    Expr::infix(left, right)
                }
                Class::Postfix => {
                    let op = self.bump();
                    left.marked(op, line, self.line)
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
                Class::Open(Bracket::Options) => {
                    let options = self.items(Bracket::Options);
                    self.expr(Node::Instance(Box::new(left), options), line)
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

    fn operand(&mut self) -> Expr {
        let line = self.here();
        let node = match self.class() {
            Some(Class::Name) => name(self.bump()),
            Some(Class::Key | Class::Declared) => return Expr::declared(self.bump(), line),
            Some(Class::Type) => {
                let of = self.bump();
                while self.accept(Class::Attribute) {}
                let at = self.here();
                let name = self.take(Class::Declared);
                return declaration(of, name, line, if name.is_some() { at } else { self.line });
            }
            Some(Class::Text) => {
                while self.accept(Class::Text) {}
                Node::Constant
            }
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = self.expression(PREFIX);
                return prefixed(op, inner, line, self.line);
            }
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            Some(Class::Open(bracket)) if self.starts() => Node::Merge(self.items(bracket)),
            Some(Class::Constant | Class::Broken) => {
                self.bump();
                Node::Constant
            }
            _ => return Expr::nothing(line, line),
        };
        self.expr(node, line)
    }
}
