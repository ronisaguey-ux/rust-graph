//! Awk from tokens: rules, statements, and one expression parser over the
//! precedence table of the gawk manual.
//!
//! `awk_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `awk_record.rs`;
//! `src/deep_facts/awk.rs` builds the same tree off the CST.

use super::awk_record::Writer;
use super::awk_tree::{bare, directive, exit, field, got, named, prefixed, printed, program, routine, rule, string_text};
use super::d_tree::{Expr, Node};
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::awk_scan::Level;
use crate::lexer::awk_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const CHOICE: u8 = 1;
const PIPE: u8 = 7;
/// `a b`
const JOIN: u8 = 8;
const PLUS: u8 = 9;
const PREFIX: u8 = 12;
const POSTFIX: u8 = 13;
/// `a && b = c` stores into `b`.
const ASSIGN: u8 = 14;
const FIELD: u8 = 15;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Either => 2,
        Level::Both => 3,
        Level::In => 4,
        Level::Match => 5,
        Level::Compare => 6,
        Level::Plus => PLUS,
        Level::Times => 10,
        Level::Power => 11,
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
    pub(super) fn run_awk(&mut self) {
        let raw = cut(self.src);
        let (mut toks, mut line) = (Vec::with_capacity(raw.len()), 1u32);
        for token in raw {
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line));
            }
            if matches!(token.class, Class::Blank | Class::End | Class::Constant | Class::Broken | Class::Directive) {
                line += self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
            }
        }
        let mut reader = Reader { src: self.src, toks, at: 0, depth: 0, line: 1 };
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            if reader.begins() {
                items.push(reader.item());
            } else {
                reader.at += 1;
            }
        }
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &program(items, line));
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
        if let Some(&(token, line)) = self.toks.get(self.at) {
            let text = &self.src[token.start..token.end];
            self.line = if matches!(token.class, Class::End | Class::Constant | Class::Broken | Class::Directive) {
                line + text.iter().filter(|byte| **byte == b'\n').count() as u32
            } else {
                line
            };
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

    fn accept_word(&mut self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text() == word && self.accept(Class::Keyword)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        matches!(
            self.class(),
            Some(
                Class::Name | Class::Bare | Class::Constant | Class::Broken | Class::Getline | Class::Prefix | Class::Field
                    | Class::Open(Bracket::Group)
            )
        )
    }

    /// True when a statement or a rule may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => self.text() != b"else",
            Some(Class::Directive | Class::Open(Bracket::Block)) => true,
            _ => self.starts(),
        }
    }

    /// What stands at the top: a function, a rule, a directive.
    fn item(&mut self) -> Expr {
        let line = self.here();
        match self.class() {
            Some(Class::Directive) => {
                let node = directive(self.bump());
                Expr::new(node, line, self.line)
            }
            _ if self.starts() => {
                let test = self.list();
                let body = self.block();
                rule(test, body, line, self.line)
            }
            _ => self.statement(),
        }
    }

    /// The statements in the braces that open here, if they do.
    fn block(&mut self) -> Option<Expr> {
        let line = self.here();
        self.accept(Class::Open(Bracket::Block)).then(|| {
            let items = self.parts(Bracket::Block).into_iter().flatten().collect();
            Expr::body(items, line, self.line)
        })
    }

    /// The statements up to the end of a bracket, with those between each `;`
    /// apart.
    fn parts(&mut self, bracket: Bracket) -> Vec<Vec<Expr>> {
        let mut parts = vec![Vec::new()];
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.begins() {
                let item = self.statement();
                parts.last_mut().expect("there is a first part").push(item);
            } else {
                if self.class() == Some(Class::End) {
                    parts.push(Vec::new());
                }
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        parts
    }

    /// The values in the bracket that opens here.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        self.accept(Class::Open(bracket));
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                items.push(self.expression(0));
            } else {
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        items
    }

    /// What a clause holds: a block or one statement.
    fn body(&mut self) -> Expr {
        let line = self.line;
        if self.accept(Class::End) || !self.begins() {
            return Expr::nothing(line, line);
        }
        let body = self.statement();
        self.accept(Class::End);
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
            Some(Class::Open(Bracket::Block)) => self.block().unwrap_or_else(|| Expr::nothing(line, line)),
            Some(Class::Keyword) => self.keyword(line),
            Some(Class::Directive) => {
                self.bump();
                Expr::nothing(line, line)
            }
            _ => {
                let items = self.list().into_iter().chain(self.block()).collect();
                Expr::list(items, true, line, self.line)
            }
        };
        self.depth -= 1;
        found
    }

    /// `a, b`
    fn list(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.starts() {
            items.push(self.expression(0));
            while self.accept(Class::Comma) {}
        }
        items
    }

    /// A value, if one stands here.
    fn valued(&mut self) -> Option<Expr> {
        self.starts().then(|| self.expression(0))
    }

    /// The head of a clause, with what stands between each `;` apart.
    fn head(&mut self) -> Vec<Vec<Expr>> {
        if self.accept(Class::Open(Bracket::Head)) { self.parts(Bracket::Head) } else { Vec::new() }
    }

    /// What an `if` or its like tests.
    fn test(&mut self) -> Expr {
        let line = self.here();
        let items = self.head().into_iter().flatten().collect();
        Expr::list(items, false, line, self.line)
    }

    /// `if (a) b; else if (c) d; else e`
    fn branches(&mut self) -> Node {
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

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let node = match word {
            b"if" => self.branches(),
            b"while" => {
                let test = self.test();
                Node::While(Box::new(test), Box::new(self.body()))
            }
            b"do" => {
                let body = self.body();
                let test = self.accept_word(b"while").then(|| self.test());
                Expr::repeated(body, test, line)
            }
            b"for" if self.class() == Some(Class::Open(Bracket::Each)) => {
                let (head, parts) = self.each();
                Expr::walked(head, parts, self.body(), line)
            }
            b"for" => {
                let head = self.head();
                Expr::counted(head, self.body(), line)
            }
            b"switch" => {
                let of = self.test();
                let body = self.block().unwrap_or_else(|| Expr::nothing(line, line));
                Expr::switched(of, body, line, self.line)
            }
            b"case" | b"default" => {
                let values = if word == b"case" { self.valued().into_iter().collect() } else { Vec::new() };
                self.accept(Class::Colon);
                Node::Case(values)
            }
            b"print" | b"printf" => {
                let is_call = self.class() == Some(Class::Open(Bracket::Call));
                let values = if is_call { self.items(Bracket::Call) } else { self.list() };
                let mut to = Vec::new();
                while self.accept(Class::Redirect) {
                    to.extend(self.valued());
                }
                return printed(word, values, to, line, self.line);
            }
            b"delete" => Node::Merge(self.list()),
            b"exit" => {
                let value = self.valued();
                return exit(value, line, self.line);
            }
            b"return" => Node::Return(self.valued().map(Box::new)),
            b"function" | b"func" => {
                let name = (self.class() == Some(Class::Routine)).then(|| self.bump());
                let params = if self.class() == Some(Class::Open(Bracket::Params)) { self.params() } else { Vec::new() };
                let body = self.block();
                return routine(name, params, body, line, self.line);
            }
            // `BEGIN`
            _ => match self.block() {
                Some(body) => body.node,
                None => Node::Constant,
            },
        };
        Expr::new(node, line, self.line)
    }

    fn params(&mut self) -> Vec<Expr> {
        let mut params = Vec::new();
        self.bump();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            let class = self.class();
            let name = self.bump();
            if class == Some(Class::Declared) {
                params.push(Expr::declared(name, line));
            }
        }
        self.accept(Class::Close(Bracket::Params));
        params
    }

    /// `(a in b)`, and how many values stand before the `in`.
    fn each(&mut self) -> (Vec<Expr>, usize) {
        let (mut items, mut parts) = (Vec::new(), None);
        self.bump();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                items.push(self.expression(0));
            } else {
                if self.class() == Some(Class::Within) {
                    parts = parts.or(Some(items.len()));
                }
                self.at += 1;
            }
        }
        self.accept(Class::Close(Bracket::Each));
        let parts = parts.unwrap_or(items.len());
        (items, parts)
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
                    let right = self.expression(CHOICE);
                    Expr::assign(op, left, right)
                }
                Class::Choice if CHOICE >= least => {
                    self.bump();
                    let chosen = self.expression(0);
                    self.accept(Class::Otherwise);
                    let other = self.expression(CHOICE);
                    Expr::choice(left, chosen, other)
                }
                Class::Infix(level) if power(level) >= least => {
                    self.bump();
                    let right = self.expression(power(level) + u8::from(level != Level::Power));
                    Expr::infix(left, right)
                }
                Class::Pipe if PIPE >= least => {
                    self.bump();
                    self.read(Some(left))
                }
                Class::Postfix if POSTFIX >= least => {
                    let (op, line) = (self.bump(), left.line);
                    left.marked(op, line, self.line)
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Index) => {
                    let (inner, line) = (self.items(Bracket::Index), left.line);
                    Expr::new(Node::Index(Box::new(left), inner), line, self.line)
                }
                _ if JOIN >= least && self.starts() => {
                    let right = self.expression(PLUS);
                    Expr::infix(left, right)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// `getline a < b`, after what is piped into it.
    fn read(&mut self, piped: Option<Expr>) -> Expr {
        let line = self.here();
        self.accept(Class::Getline);
        let places = matches!(self.class(), Some(Class::Name | Class::Field));
        let target = places.then(|| self.expression(FIELD));
        let from = self.accept(Class::Input).then(|| self.expression(PLUS));
        got(target, piped.or(from), line, self.line)
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        match self.class() {
            Some(Class::Name) => named(self.bump(), line),
            Some(Class::Bare) => bare(self.bump(), line),
            Some(Class::Getline) => self.read(None),
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = self.expression(PREFIX);
                prefixed(op, inner, line, self.line)
            }
            Some(Class::Field) => {
                self.bump();
                let (at, whole) = (self.at, self.text() == b"0");
                let inner = self.expression(FIELD);
                field(inner, whole && self.at == at + 1, line, self.line)
            }
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                Expr::list(items, false, line, self.line)
            }
            Some(Class::Constant) => {
                let raw = self.bump();
                match string_text(raw) {
                    Some(text) => Expr::new(Node::Text(text), line, self.line),
                    None => Expr::nothing(line, self.line),
                }
            }
            Some(Class::Broken) => {
                self.bump();
                Expr::nothing(line, self.line)
            }
            _ => Expr::nothing(line, line),
        }
    }
}
