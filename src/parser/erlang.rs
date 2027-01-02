//! Erlang from tokens: one expression parser over the precedence table of the
//! Erlang reference manual.
//!
//! `erlang_tokens` has decided what every token is where it stands. What the
//! tree means is in `erlang_record.rs`; `src/deep_facts/erlang.rs` builds the
//! same tree off the CST.

use std::cell::RefCell;

use super::erlang_record::Writer;
use super::erlang_tree::{unquoted, Clause, Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::erlang_tokens::{Bracket, Class, Cutter, Level};

const ANY: u8 = 0;
const MATCH: u8 = 4;
const TIMES: u8 = 11;
const PREFIX: u8 = 12;

/// How tightly an operator holds its sides, and whether it groups to the right.
fn power(level: Level) -> (u8, bool) {
    match level {
        Level::Generator => (ANY, false),
        Level::Field => (1, true),
        Level::Typed => (2, true),
        Level::Union => (3, false),
        Level::Match => (MATCH, true),
        Level::OrElse => (5, false),
        Level::AndAlso => (6, false),
        Level::Compare => (7, false),
        Level::Range => (8, false),
        Level::Join => (9, false),
        Level::Plus => (10, false),
        Level::Times => (TIMES, false),
    }
}

struct Token {
    class: Class,
    start: u32,
    end: u32,
    line: u32,
    end_line: u32,
}

struct Reader<'a> {
    src: &'a [u8],
    toks: &'a [Token],
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

thread_local! {
    static ERLANG_CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
    static ERLANG_TOKS: RefCell<Vec<Token>> = const { RefCell::new(Vec::new()) };
}

impl Parser<'_> {
    pub(super) fn run_erlang(&mut self) {
        let src = self.src;
        let src_len = src.len().min(u32::MAX as usize);
        let src = &src[..src_len];
        let mut toks = ERLANG_TOKS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        toks.clear();
        let est = src.len() / 5;
        if toks.capacity() < est {
            toks.reserve(est - toks.len());
        }
        let line = ERLANG_CUTTER.with(|cell| {
            let mut cutter = cell.borrow_mut();
            cutter.reset();
            let (mut start, mut line) = (0, 1u32);
            while start < src.len() {
                let (class, end) = cutter.next(src, start);
                let may_span = matches!(class, Class::Blank | Class::Text | Class::Attribute | Class::Macro)
                    || (class == Class::Atom && src[start] == b'\'')
                    || (class == Class::Constant && src[start] == b'$');
                let end_line = if may_span {
                    let mut nl = 0u32;
                    for &byte in &src[start..end] {
                        if byte == b'\n' {
                            nl += 1;
                        }
                    }
                    line + nl
                } else {
                    line
                };
                if !matches!(class, Class::Blank | Class::Comment) {
                    toks.push(Token { class, start: start as u32, end: end as u32, line, end_line });
                }
                line = end_line;
                start = end;
            }
            line
        });
        {
            let mut reader = Reader { src, toks: &toks, at: 0, depth: 0, line: 1 };
            let mut writer = Writer::new();
            while reader.at < reader.toks.len() {
                match reader.form() {
                    Some(form) => writer.form(self, &form),
                    None => reader.at += 1,
                }
            }
            writer.finish(self);
        }
        if toks.capacity() <= 1 << 18 {
            toks.clear();
            ERLANG_TOKS.with(|cell| *cell.borrow_mut() = toks);
        }
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
    }
}

impl<'a> Reader<'a> {
    #[inline]
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|token| token.class)
    }

    #[inline]
    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |token| &self.src[token.start as usize..token.end as usize])
    }

    #[inline]
    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |token| token.line)
    }

    #[inline]
    fn bump(&mut self) -> &'a [u8] {
        let text = self.text();
        if let Some(token) = self.toks.get(self.at) {
            self.line = token.end_line;
            self.at += 1;
        }
        text
    }

    #[inline]
    fn accept(&mut self, class: Class) -> bool {
        let found = self.class() == Some(class);
        if found {
            self.bump();
        }
        found
    }

    #[inline]
    fn accept_word(&mut self, word: &[u8]) -> bool {
        let found = self.class() == Some(Class::Keyword) && self.text() == word;
        if found {
            self.bump();
        }
        found
    }

    #[inline]
    fn expr(&self, node: Node<'a>, line: u32) -> Expr<'a> {
        Expr::new(node, line, self.line)
    }

    /// True when the next token starts an expression.
    #[inline]
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => !matches!(self.text(), b"of" | b"when" | b"after" | b"else" | b"end"),
            Some(Class::Atom | Class::Variable | Class::Macro | Class::Constant | Class::Text) => true,
            class => matches!(
                class,
                Some(Class::Open(_) | Class::Sign | Class::Not | Class::Hash | Class::Refer | Class::FunType)
            ),
        }
    }

    fn form(&mut self) -> Option<Expr<'a>> {
        let line = self.here();
        if self.class() == Some(Class::Attribute) {
            let name = self.bump();
            let (items, _) = self.listed();
            self.accept(Class::Stop);
            return Some(Expr::attribute_items(name, items, line, self.line));
        }
        let clauses = self.clauses();
        self.accept(Class::Stop);
        (!clauses.is_empty()).then(|| self.expr(Node::Function(clauses), line))
    }

    /// Expressions up to the end of a bracket or an attribute, merging adjacent
    /// values without an intermediate `Vec<Piece>`, and recording the index of
    /// the first `||` / `&&` comprehension separator if present.
    fn listed(&mut self) -> (Vec<Expr<'a>>, Option<usize>) {
        let mut items: Vec<Expr<'a>> = Vec::new();
        let mut joins = false;
        let mut bars_at = None;
        while let Some(class) = self.class().filter(|class| !matches!(class, Class::Close(_) | Class::Stop)) {
            if self.starts() {
                let value = self.expression(ANY);
                match items.pop_if(|_| joins) {
                    Some(before) => items.push(Expr::infix(b"", before, value)),
                    None => items.push(value),
                }
                joins = true;
                continue;
            }
            self.bump();
            match class {
                Class::Comma => joins = false,
                Class::Bars => {
                    if bars_at.is_none() {
                        bars_at = Some(items.len());
                    }
                    joins = false;
                }
                _ => {}
            }
        }
        (items, bars_at)
    }

    fn bracket_listed(&mut self, bracket: Bracket) -> (Vec<Expr<'a>>, Option<usize>) {
        self.bump();
        let result = self.listed();
        self.accept(Class::Close(bracket));
        result
    }

    fn clauses(&mut self) -> Vec<Clause<'a>> {
        let mut clauses = Vec::new();
        while self.starts() {
            let head = Some(self.expression(ANY));
            let tests = if self.accept_word(b"when") { self.tests() } else { Vec::new() };
            clauses.push(Clause { head, tests, body: self.arrow() });
            if !self.accept(Class::Semicolon) {
                break;
            }
        }
        clauses
    }

    /// The clauses of an `if`, and what a `receive` does after a while.
    fn tested(&mut self) -> Vec<Clause<'a>> {
        let mut clauses = Vec::new();
        while self.starts() {
            clauses.push(Clause { head: None, tests: self.tests(), body: self.arrow() });
            if !self.accept(Class::Semicolon) {
                break;
            }
        }
        clauses
    }

    fn tests(&mut self) -> Vec<Expr<'a>> {
        let mut tests = Vec::new();
        while self.starts() {
            tests.push(self.expression(ANY));
            if !self.accept(Class::Comma) && !self.accept(Class::Semicolon) {
                break;
            }
        }
        tests
    }

    fn arrow(&mut self) -> Option<Expr<'a>> {
        let line = self.here();
        self.accept(Class::Arrow).then(|| self.body(line))
    }

    fn body(&mut self, line: u32) -> Expr<'a> {
        let mut items = Vec::new();
        while self.starts() {
            items.push(self.expression(ANY));
            if !self.accept(Class::Comma) {
                break;
            }
        }
        self.expr(Node::Body(items), line)
    }

    fn expression(&mut self, least: u8) -> Expr<'a> {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let mut left = self.operand();
        while let Some(class) = self.class() {
            let level = match class {
                Class::Infix(level) => Some(level),
                Class::Sign => Some(Level::Plus),
                _ => None,
            };
            left = match class {
                _ if level.is_some_and(|level| power(level).0 >= least) => {
                    let (power, right) = level.map_or((ANY, false), power);
                    let op = self.bump();
                    let right = self.expression(power + u8::from(!right));
                    Expr::infix(op, left, right)
                }
                Class::Colon => {
                    self.bump();
                    let right = self.operand();
                    Expr::remote(left, right)
                }
                Class::Open(Bracket::Group) => {
                    let (args, _) = self.bracket_listed(Bracket::Group);
                    Expr::call_args(left, args, self.line)
                }
                Class::Hash => self.record(Some(left), line),
                Class::Text | Class::Macro | Class::Variable => {
                    let right = self.operand();
                    Expr::infix(b"", left, right)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// `#name{...}`, `#name.field`, `#module:name{...}`
    fn record(&mut self, base: Option<Expr<'a>>, line: u32) -> Expr<'a> {
        self.bump();
        let mut field = None;
        while matches!(self.class(), Some(Class::Atom | Class::Variable | Class::Macro)) {
            self.bump();
            if !self.accept(Class::Colon) {
                break;
            }
        }
        if self.class() == Some(Class::Open(Bracket::Tuple)) {
            let (mut items, bars) = self.bracket_listed(Bracket::Tuple);
            if base.is_none() {
                if let Some(at) = bars {
                    let parts = items.split_off(at);
                    return Expr::new(Node::Comprehension(items, parts), line, self.line);
                }
            }
            return Expr::record_items(base.map(Box::new), items, line, self.line);
        }
        if self.accept(Class::Dot) {
            field = Some(unquoted(self.bump()));
        }
        match (field, base) {
            (Some(field), Some(base)) => Expr::new(Node::Field(Box::new(base), field), line, self.line),
            (None, Some(base)) => base,
            _ => Expr::nothing(line, self.line),
        }
    }

    fn operand(&mut self) -> Expr<'a> {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Atom) => Node::atom(self.bump()),
            Some(Class::Variable) => Node::variable(self.bump()),
            Some(Class::Constant) => Node::constant(self.bump()),
            Some(Class::Text) => Node::text(self.bump()),
            Some(Class::Macro) => {
                let name = Node::of_macro(self.bump());
                let name = self.expr(name, line);
                let follows = self.depth < MAX_DEPTH
                    && self.starts()
                    && !matches!(self.class(), Some(Class::Open(Bracket::Group) | Class::Sign | Class::Not | Class::Hash));
                if !follows {
                    return name;
                }
                self.depth += 1;
                let follower = self.operand();
                self.depth -= 1;
                return Expr::after_macro(name, follower);
            }
            Some(Class::Sign | Class::Not) => {
                self.bump();
                return Expr::prefixed(self.expression(PREFIX), line);
            }
            Some(Class::Hash) => return self.record(None, line),
            Some(Class::Open(bracket)) => {
                let open = self.text();
                let (mut items, bars) = self.bracket_listed(bracket);
                if let Some(at) = bars {
                    let parts = items.split_off(at);
                    Node::Comprehension(items, parts)
                } else {
                    Node::bracket_items(open, items)
                }
            }
            Some(Class::Refer) => {
                self.bump();
                let inner = self.expression(TIMES);
                return Expr::refer(inner, line, self.line);
            }
            Some(Class::FunType) => {
                self.bump();
                self.bracket_listed(Bracket::Group);
                Node::Constant
            }
            _ => self.keyword(),
        };
        self.expr(node, line)
    }

    fn keyword(&mut self) -> Node<'a> {
        let line = self.here();
        let node = match self.bump() {
            b"catch" => return self.expression(MATCH).node,
            b"case" => {
                let of = self.expression(ANY);
                self.accept_word(b"of");
                Node::Case(Box::new(of), self.clauses())
            }
            b"if" => Node::Case(Box::new(Expr::nothing(line, line)), self.tested()),
            b"receive" => {
                let mut clauses = self.clauses();
                if self.accept_word(b"after") {
                    clauses.append(&mut self.tested());
                }
                Node::Case(Box::new(Expr::nothing(line, line)), clauses)
            }
            b"try" => {
                let body = self.body(line);
                let arms = if self.accept_word(b"of") { self.clauses() } else { Vec::new() };
                let handlers = if self.accept(Class::Handlers) { self.clauses() } else { Vec::new() };
                let last = self.here();
                let last = self.accept_word(b"after").then(|| self.body(last));
                Node::Try(Box::new(Try { body, arms, handlers, last }))
            }
            b"maybe" => {
                let body = self.body(line);
                let handlers = if self.accept_word(b"else") { self.clauses() } else { Vec::new() };
                Node::Try(Box::new(Try { body, arms: Vec::new(), handlers, last: None }))
            }
            b"begin" => self.body(line).node,
            _ => Node::Fun(self.clauses()),
        };
        self.accept_word(b"end");
        node
    }
}
