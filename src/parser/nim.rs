//! Nim from tokens: one expression parser over the precedence table of the Nim
//! manual.
//!
//! `nim_tokens` has decided what every token is where it stands and where blocks
//! open and close, so nothing here looks at a blank. What the tree means is in
//! `nim_record.rs`; `src/deep_facts/nim.rs` builds the same tree off the CST.

use super::fortran::MAX_DEPTH;
use super::nim_tree::{name, unquoted, Expr, Node, Try};
use crate::lexer::nim_scan::Level;
use crate::lexer::nim_tokens::{Bracket, Class};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const ASSIGN: u8 = 0;
const PAIR: u8 = 1;
const VALUE: u8 = 2;
const ARGUMENT: u8 = 3;
const PREFIX: u8 = 13;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Update => ASSIGN,
        Level::Arrow => ARGUMENT,
        Level::Other => 4,
        Level::Or => 5,
        Level::And => 6,
        Level::Compare => 7,
        Level::Range => 8,
        Level::Join => 9,
        Level::Plus => 10,
        Level::Times => 11,
        Level::Power => 12,
    }
}

struct Token {
    class: Class,
    start: usize,
    end: usize,
    line: u32,
}

struct Reader<'a> {
    src: &'a [u8],
    toks: Vec<Token>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl<'a> Reader<'a> {
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|token| token.class)
    }

    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |token| token.line)
    }

    fn bump(&mut self) -> &'a [u8] {
        let text = self.text();
        if let Some(token) = self.toks.get(self.at) {
            self.line = token.line + text.iter().filter(|byte| **byte == b'\n').count() as u32;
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

    fn is_word(&self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text() == word
    }

    fn accept_word(&mut self, word: &[u8]) -> bool {
        let found = self.is_word(word);
        if found {
            self.bump();
        }
        found
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value or a statement may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                !matches!(self.text(), b"of" | b"elif" | b"else" | b"except" | b"finally" | b"in" | b"do")
            }
            Some(Class::Open(bracket)) => {
                matches!(bracket, Bracket::Group | Bracket::Array | Bracket::Table | Bracket::Pragma)
            }
            class => matches!(class, Some(Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Prefix)),
        }
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            match self.starts() {
                true => items.push(self.list()),
                false => self.at += 1,
            }
        }
        items
    }

    /// The body that a `:` or a `=` opens, if there is one.
    fn body(&mut self, line: u32) -> Expr {
        let mut items = Vec::new();
        if self.accept(Class::Open(Bracket::Block)) {
            items = self.lines();
            self.accept(Class::Close(Bracket::Block));
        }
        while self.starts() {
            items.push(self.list());
            while self.accept(Class::Also) {}
        }
        Expr::body(items, line, self.line)
    }

    /// `a, b: int = c`
    fn list(&mut self) -> Expr {
        let line = self.here();
        let items = self.listed();
        Expr::list(items, line, self.line)
    }

    fn listed(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.starts() {
            items.push(self.expression(ANY));
            if !self.accept(Class::ListComma) {
                break;
            }
        }
        items
    }

    /// What stands in a bracket, from its opening token on, and whether it is
    /// statements.
    fn items(&mut self, bracket: Bracket) -> (Vec<Expr>, bool) {
        self.bump();
        let (mut items, mut statements) = (Vec::new(), false);
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                items.push(self.expression(ANY));
            } else {
                statements |= self.class() == Some(Class::Semicolon);
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        (items, statements)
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
                Class::Assign if ASSIGN >= least => {
                    let op = self.bump();
                    let right = self.expression(ASSIGN);
                    Expr::assign(op, left, right)
                }
                Class::Infix(Level::Update) if ASSIGN >= least => {
                    let op = self.bump();
                    let right = self.expression(ASSIGN);
                    Expr::assign(op, left, right)
                }
                Class::Colon if PAIR >= least => {
                    self.bump();
                    let right = self.expression(PAIR + 1);
                    Expr::pair(left, right)
                }
                Class::Do if VALUE >= least => {
                    self.bump();
                    let mut parts = vec![self.body(line)];
                    self.arms(&mut parts);
                    let body = if parts.len() > 1 { Expr::body(parts, line, self.line) } else { parts.remove(0) };
                    Expr::block(left, Vec::new(), body, self.line)
                }
                Class::Keyword if VALUE >= least && self.is_word(b"do") => {
                    self.bump();
                    let given = self.class() == Some(Class::Open(Bracket::Params));
                    let params = if given { self.items(Bracket::Params).0 } else { Vec::new() };
                    if self.accept(Class::Infix(Level::Arrow)) {
                        self.expression(ARGUMENT);
                    }
                    self.accept(Class::Then);
                    let body = self.body(line);
                    Expr::block(left, params, body, self.line)
                }
                Class::Infix(level) if power(level) >= least => {
                    let op = self.bump();
                    let right = self.expression(power(level) + u8::from(level != Level::Power));
                    Expr::infix(op, left, right)
                }
                Class::Export => {
                    self.bump();
                    self.expr(Node::Exported(Box::new(left)), line)
                }
                Class::Open(Bracket::Pragma) => {
                    self.items(Bracket::Pragma);
                    left
                }
                Class::Dot => {
                    self.bump();
                    let at = self.here();
                    match self.class() {
                        Some(Class::Name) => Expr::member(left, name(self.bump()), at),
                        _ => left,
                    }
                }
                Class::Open(Bracket::Call) => {
                    let (args, _) = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(bracket @ (Bracket::Index | Bracket::Lookup)) => {
                    let (inner, _) = self.items(bracket);
                    self.expr(Node::Index(Box::new(left), inner), line)
                }
                Class::Raw => {
                    let at = self.here();
                    let text = unquoted(self.bump());
                    let text = self.expr(text, at);
                    Expr::call(left, vec![text], self.line)
                }
                Class::Argument | Class::Single => {
                    self.bump();
                    let mut args = vec![self.expression(ARGUMENT)];
                    while class == Class::Argument && self.accept(Class::ArgumentComma) {
                        if self.starts() {
                            args.push(self.expression(ARGUMENT));
                        }
                    }
                    Expr::call(left, args, self.line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Name) => Node::Name(name(self.bump())),
            Some(Class::Text) => unquoted(self.bump()),
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = self.expression(PREFIX);
                return Expr::prefixed(op, inner, line);
            }
            Some(Class::Open(Bracket::Group)) => {
                let (items, statements) = self.items(Bracket::Group);
                return Expr::group(items, statements, line, self.line);
            }
            Some(Class::Open(Bracket::Array)) => Node::List(self.items(Bracket::Array).0),
            Some(Class::Open(Bracket::Table)) => Node::Table(self.items(Bracket::Table).0),
            Some(Class::Open(bracket)) => {
                self.items(bracket);
                Node::Constant
            }
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }

    fn pragma(&mut self) {
        if self.class() == Some(Class::Open(Bracket::Pragma)) {
            self.items(Bracket::Pragma);
        }
    }

    /// `test: body`
    fn arm(&mut self) -> (Option<Expr>, Expr) {
        let line = self.here();
        let test = self.list();
        self.accept(Class::Then);
        (Some(test), self.body(line))
    }

    /// The `elif` and the `else` after a first arm, and the `of` of a `case`.
    fn others(&mut self, arms: &mut Vec<(Option<Expr>, Expr)>, case: bool) {
        loop {
            let line = self.here();
            if self.accept_word(b"else") {
                self.accept(Class::Then);
                return arms.push((None, self.body(line)));
            } else if case && self.accept_word(b"of") || self.accept_word(b"elif") {
                arms.push(self.arm());
            } else {
                return;
            }
        }
    }

    /// The arms a macro takes after its body.
    fn arms(&mut self, parts: &mut Vec<Expr>) {
        loop {
            let mut arms = Vec::new();
            self.others(&mut arms, true);
            if self.accept_word(b"except") || self.accept_word(b"finally") {
                arms.push(self.arm());
            } else if arms.is_empty() {
                return;
            }
            parts.extend(arms.into_iter().map(|(_, arm)| arm));
        }
    }

    fn attempt(&mut self, line: u32) -> Node {
        self.accept(Class::Then);
        let mut parts = Try { body: self.body(line), handlers: Vec::new(), last: None };
        loop {
            let line = self.here();
            if self.accept_word(b"except") {
                let name = self.list().rescued();
                self.accept(Class::Then);
                parts.handlers.push((name, self.body(line)));
            } else if self.accept_word(b"finally") {
                self.accept(Class::Then);
                parts.last = Some(self.body(line));
            } else {
                return Node::Try(Box::new(parts));
            }
        }
    }
}
