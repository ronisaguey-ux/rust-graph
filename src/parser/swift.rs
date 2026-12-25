//! Swift from tokens: declarations, statements, and one expression parser over
//! the precedence table of the language.
//!
//! `swift_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `swift_record.rs`;
//! `src/deep_facts/swift.rs` builds the same tree off the CST.

use super::d_tree::{Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::swift_record::Writer;
use super::swift_tree::{
    accessor, argument, assign, bare, closure, exposed, exposes, guarded, handler, header, import, item, kind, member, name, pattern, property,
    routine, selector, switched, thrown, trailed, typed, walked, Code,
};
use super::Parser;
use crate::lexer::swift_scan::Level;
use crate::lexer::swift_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const PAIR: u8 = 0;
const VALUE: u8 = 1;
const CHOICE: u8 = 2;
const PREFIX: u8 = 12;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Own => 3,
        Level::Either => 4,
        Level::Both => 5,
        Level::Compare => 6,
        Level::Fallback => 7,
        Level::Range => 8,
        Level::Plus => 9,
        Level::Times => 10,
        Level::Shift => 11,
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
    pub(super) fn run_swift(&mut self) {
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

    fn accept_word(&mut self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text() == word && self.accept(Class::Keyword)
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::List | Bracket::Closure | Bracket::Taking),
            Some(Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Quote | Class::Declared | Class::Type) => true,
            Some(Class::Implicit | Class::KeyPath | Class::Selector | Class::Inline | Class::Prefix) => true,
            _ => false,
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => !matches!(self.text(), b"else" | b"catch" | b"case" | b"default"),
            Some(Class::Import | Class::Alias | Class::Routine | Class::Item | Class::Accessor) => true,
            _ => self.starts(),
        }
    }

    /// The value that starts here, if one does.
    fn maybe(&mut self) -> Option<Expr> {
        self.starts().then(|| self.expression(ANY))
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let (mut items, mut shown) = (Vec::new(), false);
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.class() == Some(Class::Modifier) {
                shown |= exposes(self.bump());
            } else if self.class() == Some(Class::Attribute) {
                items.extend(self.attribute());
            } else if let Some(label) = self.label() {
                items.push(label);
            } else if self.begins() {
                let mut found = self.statement();
                if std::mem::take(&mut shown) {
                    exposed(&mut found);
                }
                items.push(found);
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

    fn label(&mut self) -> Option<Expr> {
        let line = self.here();
        let values = if self.accept_word(b"case") {
            self.patterns()
        } else if self.accept_word(b"default") {
            Vec::new()
        } else {
            return None;
        };
        self.accept(Class::Colon);
        Some(self.expr(Node::Case(values), line))
    }

    /// What an attribute is given, if anything.
    fn attribute(&mut self) -> Option<Expr> {
        let line = self.here();
        self.bump();
        (self.class() == Some(Class::Open(Bracket::Given))).then(|| {
            let items = self.items(Bracket::Given);
            self.expr(Node::Merge(items), line)
        })
    }

    /// The block of a clause.
    fn body(&mut self) -> Expr {
        let line = self.here();
        match self.block(Bracket::Block) {
            Some(items) => self.expr(Node::Body(items), line),
            None => Expr::nothing(self.line, self.line),
        }
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let node = match self.class() {
            Some(Class::Import) => import(self.bump()),
            Some(Class::Alias) => {
                self.bump();
                Node::Constant
            }
            Some(Class::Routine) => self.routine(line),
            Some(Class::Item) => {
                let name = self.bump();
                let params = self.params();
                if self.accept(Class::Assign) {
                    self.maybe();
                }
                item(name, params)
            }
            Some(Class::Accessor) => {
                let word = self.bump();
                let params = self.params();
                while self.accept(Class::Modifier) {}
                let body = self.block(Bracket::Block);
                self.depth -= 1;
                return accessor(word, params, body, line, self.line);
            }
            Some(Class::Keyword) => self.keyword(line),
            _ => {
                let found = self.expression(ANY);
                self.depth -= 1;
                return found;
            }
        };
        self.depth -= 1;
        self.expr(node, line)
    }

    /// What stands in a bracket, from its opening token on.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        if !self.accept(Class::Open(bracket)) {
            return items;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            if self.class() == Some(Class::Label) {
                let label = self.bump();
                let value = self.maybe();
                items.push(argument(label, value, line));
            } else if self.class() == Some(Class::Attribute) {
                self.attribute();
            } else if let Some(item) = self.maybe() {
                items.push(item);
            } else {
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        items
    }

    fn params(&mut self) -> Vec<Expr> {
        self.items(Bracket::Params)
    }

    /// What an `if` or its like tests, and what a `for` declares.
    fn test(&mut self) -> Expr {
        let (line, mut items, mut case) = (self.here(), Vec::new(), false);
        loop {
            if self.class() == Some(Class::Modifier) {
                case |= self.bump() == b"case";
            } else if self.accept(Class::Comma) {
                case = false;
            } else if let Some(found) = self.maybe() {
                items.push(if case { pattern(found) } else { found });
            } else {
                return self.expr(Node::Body(items), line);
            }
        }
    }

    /// `where test`
    fn clause(&mut self) -> Option<Expr> {
        let line = self.here();
        self.accept(Class::Where).then(|| {
            let items = self.maybe().into_iter().collect();
            self.expr(Node::Body(items), line)
        })
    }

    /// What a `case` or a `catch` tests for.
    fn patterns(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        loop {
            if let Some(test) = self.clause() {
                items.push(test);
            } else if let Some(found) = self.maybe() {
                items.push(pattern(found));
            } else if !self.accept(Class::Modifier) && !self.accept(Class::Comma) {
                return items;
            }
        }
    }

    /// `if`, after that word.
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

    /// `switch`, after that word.
    fn choices(&mut self, line: u32) -> Node {
        let of = self.maybe().unwrap_or_else(|| Expr::nothing(line, line));
        let items = self.block(Bracket::Block).unwrap_or_default();
        switched(of, items, line, self.line)
    }

    /// `do`, after that word.
    fn attempt(&mut self) -> Node {
        while self.accept(Class::Modifier) {}
        let body = self.body();
        let mut handlers = Vec::new();
        while self.accept_word(b"catch") {
            let tests = self.patterns();
            handlers.push(handler(tests, self.body()));
        }
        if handlers.is_empty() {
            return Node::Body(vec![body]);
        }
        Node::Try(Box::new(Try { body, handlers, last: None }))
    }
}
