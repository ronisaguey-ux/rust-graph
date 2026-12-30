//! Lua from tokens: statements, and one expression parser over the precedence
//! table of the Lua manual.
//!
//! `lua_tokens` has decided what every token is where it stands, so nothing here
//! looks ahead. What the tree means is in `lua_record.rs`;
//! `src/deep_facts/lua.rs` builds the same tree off the CST.

use super::d_tree::{Expr, Node};
use super::fortran::MAX_DEPTH;
use super::lua_record::Writer;
use super::lua_tree::{call, field, index, routine, stored, table, text};
use super::Parser;
use crate::lexer::lua_scan::Level;
use crate::lexer::lua_tokens::{cut, Bracket, Class, Token};

/// How tightly an operator before a value holds, among the levels of `power`.
const PREFIX: u8 = 11;

/// Token classes that may span multiple lines (contain `\n`).
#[inline]
fn may_span_lines(class: Class) -> bool {
    matches!(
        class,
        Class::Blank
            | Class::Comment
            | Class::Text
            | Class::Argument
            | Class::Keyword
            | Class::Routine
            | Class::Jump
            | Class::Attribute
    )
}

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Either => 1,
        Level::Both => 2,
        Level::Compare => 3,
        Level::Or => 4,
        Level::Xor => 5,
        Level::And => 6,
        Level::Shift => 7,
        Level::Concat => 8,
        Level::Plus => 9,
        Level::Times => 10,
        Level::Power => 12,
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
    pub(super) fn run_lua(&mut self) {
        let tokens = cut(self.src);
        let (mut toks, mut line) = (Vec::with_capacity(tokens.len() / 2 + 1), 1u32);
        for token in tokens {
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line));
            }
            if may_span_lines(token.class) {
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
            self.line = if may_span_lines(token.class) {
                line + text.iter().filter(|byte| **byte == b'\n').count() as u32
            } else {
                *line
            };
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
        matches!(
            self.class(),
            Some(
                Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Prefix | Class::Closure
                    | Class::Open(Bracket::Group | Bracket::Table)
            )
        )
    }

    /// The statements up to the word that ends or continues the block, which is
    /// left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while let Some(class) = self.class() {
            match class {
                Class::Keyword if matches!(self.text(), b"end" | b"else" | b"elseif" | b"until") => break,
                Class::Keyword if !matches!(self.text(), b"in" | b"then") => items.push(self.statement()),
                Class::Close(_) => break,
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
        let found = if self.class() == Some(Class::Keyword) {
            self.keyword(line)
        } else {
            let targets = self.list();
            let values = if self.accept(Class::Assign) { self.list() } else { Vec::new() };
            stored(targets, values, line, self.line)
        };
        self.depth -= 1;
        found
    }

    /// `a, b`
    fn list(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.starts() {
            items.push(self.expression(0));
            if !self.accept(Class::Comma) {
                break;
            }
        }
        items
    }

    /// The value that stands here, or nothing.
    fn valued(&mut self) -> Expr {
        let line = self.here();
        if self.starts() { self.expression(0) } else { Expr::nothing(line, line) }
    }

    /// `a, b <const>`
    fn declared(&mut self) -> Vec<Expr> {
        let mut names = Vec::new();
        loop {
            let line = self.here();
            match self.class() {
                Some(Class::Declared) => names.push(Expr::declared(self.bump(), line)),
                Some(Class::Attribute | Class::Comma) => drop(self.bump()),
                _ => return names,
            }
        }
    }

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let node = match word {
            b"local" | b"global" => {
                let names = self.declared();
                let values = if self.accept(Class::Assign) { self.list() } else { Vec::new() };
                return stored(names, values, line, self.line);
            }
            b"if" => self.branches(),
            b"while" => {
                let test = self.valued();
                self.accept_word(b"do");
                let body = self.block();
                self.accept_word(b"end");
                Node::While(Box::new(test), Box::new(body))
            }
            b"for" => {
                let mut head = self.declared();
                let parts = head.len();
                if self.accept(Class::Assign) || self.accept_word(b"in") {
                    head.append(&mut self.list());
                }
                self.accept_word(b"do");
                let body = self.block();
                self.accept_word(b"end");
                Expr::walked(head, parts, body, line)
            }
            b"repeat" => {
                let body = self.block();
                let test = self.accept_word(b"until").then(|| self.valued());
                Expr::repeated(body, test, line)
            }
            b"do" => {
                let items = self.lines();
                self.accept_word(b"end");
                Node::Body(items)
            }
            b"return" => {
                let at = self.here();
                let values = self.list();
                Node::Return((!values.is_empty()).then(|| Box::new(Expr::list(values, false, at, self.line))))
            }
            _ => {
                let name = self.take(Class::Routine);
                return self.routine(word, name, line);
            }
        };
        self.expr(node, line)
    }

    /// `if a then b elseif c then d else e end`, after the `if`.
    fn branches(&mut self) -> Node {
        let mut arms = Vec::new();
        loop {
            let test = self.valued();
            self.accept_word(b"then");
            arms.push((Some(test), self.block()));
            if self.accept_word(b"elseif") {
                continue;
            }
            if self.accept_word(b"else") {
                arms.push((None, self.block()));
            }
            self.accept_word(b"end");
            return Node::Branch(arms);
        }
    }

    /// `(a, b) c end`, after the name.
    fn routine(&mut self, word: &[u8], name: Option<&[u8]>, line: u32) -> Expr {
        let mut params = Vec::new();
        if self.accept(Class::Open(Bracket::Params)) {
            while !matches!(self.class(), None | Some(Class::Close(_))) {
                params.append(&mut self.declared());
                if !matches!(self.class(), None | Some(Class::Close(_))) {
                    self.at += 1;
                }
            }
            self.accept(Class::Close(Bracket::Params));
        }
        let body = self.block();
        self.accept_word(b"end");
        routine(word, name, params, body, line, self.line)
    }

    /// The items in a bracket, from its opening token on.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        self.accept(Class::Open(bracket));
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            match self.class() {
                Some(Class::Key) => {
                    let key = Expr::declared(self.bump(), line);
                    items.push(self.field(vec![key], line));
                }
                Some(Class::Open(Bracket::Key)) => {
                    let key = self.items(Bracket::Key);
                    items.push(self.field(key, line));
                }
                _ if self.starts() => items.push(self.expression(0)),
                _ => self.at += 1,
            }
        }
        self.accept(Class::Close(bracket));
        items
    }

    /// `= value`, after the key.
    fn field(&mut self, key: Vec<Expr>, line: u32) -> Expr {
        let value = (self.accept(Class::Pair) && self.starts()).then(|| self.expression(0));
        field(key, value, line, self.line)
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
                Class::Infix(level) if power(level) >= least => {
                    self.bump();
                    let right = matches!(level, Level::Concat | Level::Power);
                    if self.starts() { Expr::infix(left, self.expression(power(level) + u8::from(!right))) } else { left }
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
                Class::Open(Bracket::Fields) => {
                    let at = self.here();
                    let fields = table(self.items(Bracket::Fields));
                    let fields = self.expr(fields, at);
                    call(left, vec![fields], self.line)
                }
                Class::Argument => {
                    let at = self.here();
                    let arg = text(self.bump());
                    let arg = self.expr(arg, at);
                    call(left, vec![arg], self.line)
                }
                Class::Open(Bracket::Index) => {
                    let inner = self.items(Bracket::Index);
                    index(left, inner, self.line)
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
            Some(Class::Name) => Node::Name(String::from_utf8_lossy(self.bump()).into_owned()),
            Some(Class::Text) => text(self.bump()),
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = if self.starts() { self.expression(PREFIX) } else { Expr::nothing(line, line) };
                return inner.marked(op, line, self.line);
            }
            Some(Class::Closure) => {
                let word = self.bump();
                return self.routine(word, None, line);
            }
            Some(Class::Open(Bracket::Table)) => table(self.items(Bracket::Table)),
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }
}
