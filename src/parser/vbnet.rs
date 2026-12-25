//! Visual Basic from tokens: one expression parser over the precedence table of
//! the language, and one function for the statements.
//!
//! `visual_basic_tokens` has decided what every token is where it stands and
//! where blocks open and close, so nothing here looks at a blank. What the tree
//! means is in `vbnet_record.rs`; `src/deep_facts/vbnet.rs` builds the same tree
//! off the CST.

use super::fortran::MAX_DEPTH;
use super::vbnet_record::Writer;
use super::vbnet_tree::{name, Clause, Expr, Node, Routine};
use super::Parser;
use crate::lexer::visual_basic_scan::interpolated;
use crate::lexer::visual_basic_tokens::{Bracket, Class, Cutter, Level};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const ASSIGN: u8 = 0;
const NAMED: u8 = 1;
const TYPED: u8 = 2;
const NOT: u8 = 7;
const COMPARE: u8 = 8;
const PREFIX: u8 = 15;
/// Only what follows a value: a type.
const TYPE: u8 = 17;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Range => 3,
        Level::Xor => 4,
        Level::Or => 5,
        Level::And => 6,
        Level::Compare => COMPARE,
        Level::Shift => 9,
        Level::Join => 10,
        Level::Plus => 11,
        Level::Modulo => 12,
        Level::Quotient => 13,
        Level::Times => 14,
        Level::Power => 16,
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

fn breaks(text: &[u8]) -> u32 {
    text.iter().filter(|byte| **byte == b'\n').count() as u32
}

impl Parser<'_> {
    pub(super) fn run_vbnet(&mut self) {
        let mut reader = Reader::over(self.src, 1, 0);
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            items.append(&mut reader.lines());
            reader.at += 1;
        }
        let line = 1 + breaks(self.src);
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &Expr::body(items, 1, line));
    }
}

/// What the holes of `$"a {b} {c:N2}"` name. Both readers read them here: the
/// text is one token to either.
pub(crate) fn holes(text: &[u8], line: u32, depth: u32) -> Node {
    if !text.starts_with(b"$") || depth >= MAX_DEPTH {
        return Node::Constant;
    }
    let (mut first, mut counted) = (line, 0);
    let read = |(from, to): (usize, usize)| {
        first += breaks(&text[counted..from]);
        counted = from;
        Reader::over(&text[from..to], first, depth + 1).expression(ANY)
    };
    Node::Merge(interpolated(text, 0).1.into_iter().map(read).collect())
}

impl<'a> Reader<'a> {
    fn over(src: &'a [u8], mut line: u32, depth: u32) -> Reader<'a> {
        let (mut cutter, mut toks) = (Cutter::default(), Vec::new());
        let (mut start, first) = (0, line);
        while start < src.len() || cutter.owes() > 0 {
            let (class, end) = cutter.next(src, start);
            if !matches!(class, Class::Blank | Class::Comment) {
                toks.push(Token { class, start, end, line });
            }
            line += breaks(&src[start..end]);
            start = end;
        }
        Reader { src, toks, at: 0, depth, line: first }
    }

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
            self.line = token.line + breaks(text);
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
        self.class() == Some(Class::Keyword) && self.text().eq_ignore_ascii_case(word)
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

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => self.is_word(b"new"),
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::Array | Bracket::Members),
            Some(Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Prefix | Class::Not) => true,
            class => matches!(class, Some(Class::Lambda | Class::Query | Class::Dot)),
        }
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            items.extend(self.statement());
        }
        items
    }

    /// The statements of the block that opens here, if one does.
    fn block(&mut self) -> Option<Vec<Expr>> {
        self.accept(Class::Open(Bracket::Block)).then(|| {
            let items = self.lines();
            self.accept(Class::Close(Bracket::Block));
            items
        })
    }

    fn body(&mut self, line: u32) -> Expr {
        let items = self.block().unwrap_or_default();
        Expr::body(items, line, self.line)
    }

    /// `a, b As c = d`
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

    /// The values in a bracket, from its opening token on.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.bump();
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            match self.class() {
                Some(Class::Open(Bracket::Attribute)) => drop(self.items(Bracket::Attribute)),
                _ if self.starts() => items.push(self.expression(ANY)),
                _ => self.at += 1,
            }
        }
        self.accept(Class::Close(bracket));
        items
    }

    fn value(&mut self) -> Option<Expr> {
        self.starts().then(|| self.expression(ANY))
    }

    /// The value of a statement that must have one.
    fn given(&mut self) -> Expr {
        let line = self.here();
        self.value().unwrap_or_else(|| Expr::nothing(line, line))
    }

    /// `As a`, `As <b> a`
    fn declared_type(&mut self) -> Option<Expr> {
        if !self.accept_word(b"as") {
            return None;
        }
        while self.class() == Some(Class::Open(Bracket::Attribute)) {
            self.items(Bracket::Attribute);
        }
        let line = self.here();
        Some(if self.starts() { self.expression(TYPE) } else { Expr::nothing(line, line) })
    }

    fn statement(&mut self) -> Option<Expr> {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.at += 1;
            return None;
        }
        self.depth += 1;
        let found = match self.class() {
            Some(Class::Open(Bracket::Attribute)) => {
                let items = self.items(Bracket::Attribute);
                Some(Expr::body(items, line, self.line))
            }
            Some(Class::Modifier) => {
                let mut modifiers = Vec::new();
                while self.class() == Some(Class::Modifier) {
                    modifiers.push(self.bump());
                }
                let items = match self.class() {
                    Some(Class::Routine) => vec![self.routine()],
                    Some(Class::Type) => vec![self.class_type()],
                    _ => self.listed(),
                };
                Some(Expr::declared(&modifiers, items, line, self.line))
            }
            Some(Class::Routine) => Some(self.routine()),
            Some(Class::Type) => Some(self.class_type()),
            Some(Class::ElseIf) => {
                self.bump();
                let test = self.given();
                self.accept_word(b"then");
                Some(self.expr(Node::Clause(Clause::Arm, Some(Box::new(test))), line))
            }
            Some(Class::Jump) => {
                self.bump();
                while matches!(self.class(), Some(Class::Name | Class::Constant | Class::Comma | Class::Prefix)) {
                    self.bump();
                }
                None
            }
            Some(Class::Keyword) if !self.is_word(b"new") => self.keyword(line),
            _ if self.starts() => {
                let items = self.listed();
                Some(Expr::group(items, line, self.line))
            }
            _ => {
                self.bump();
                None
            }
        };
        self.depth -= 1;
        found
    }

}
