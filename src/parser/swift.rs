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
    accessor, argument, assign, bare, closure, concealed, exposed, exposes, guarded, handler, header, hides, import, item, kind, member, name,
    pattern, property, routine, selector, switched, thrown, trailed, typed, walked, Code, SWIFT_CASE, SWIFT_ENUM, SWIFT_OPEN_MEMBERS,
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
    toks: Vec<(Token, u32, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_swift(&mut self) {
        let (mut toks, mut line) = (Vec::with_capacity(self.src.len() / 6), 1);
        for token in cut(self.src) {
            let start_line = line;
            line += self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, start_line, line));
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
        self.toks.get(self.at).map(|(token, _, _)| token.class)
    }

    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |(token, _, _)| &self.src[token.start..token.end])
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line, _)| *line)
    }

    fn bump(&mut self) -> &'a [u8] {
        if let Some((token, _, end_line)) = self.toks.get(self.at) {
            let text = &self.src[token.start..token.end];
            self.line = *end_line;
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
        let (mut items, mut shown, mut hidden) = (Vec::new(), false, false);
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.class() == Some(Class::Modifier) {
                let word = self.bump();
                shown |= exposes(word);
                hidden |= hides(word);
            } else if self.class() == Some(Class::Attribute) {
                items.extend(self.attribute());
            } else if let Some(label) = self.label() {
                items.push(label);
            } else if self.begins() {
                let mut found = self.statement();
                let was_shown = std::mem::take(&mut shown);
                let was_hidden = std::mem::take(&mut hidden);
                if was_shown {
                    exposed(&mut found);
                } else if was_hidden {
                    concealed(&mut found);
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
                self.depth -= 1;
                let mut expr = self.expr(item(name, params), line);
                expr.swift_flags = SWIFT_CASE;
                return expr;
            }
            Some(Class::Accessor) => {
                let word = self.bump();
                let params = self.params();
                while self.accept(Class::Modifier) {}
                let body = self.block(Bracket::Block);
                self.depth -= 1;
                return accessor(word, params, body, line, self.line);
            }
            Some(Class::Keyword) => {
                let expr = self.keyword(line);
                self.depth -= 1;
                return expr;
            }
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

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let node = match word {
            b"let" | b"var" => self.properties(),
            b"func" | b"macro" => self.routine(line),
            b"if" => self.branches(),
            b"guard" => {
                let test = self.test();
                let other = self.accept_word(b"else").then(|| self.body());
                guarded(test, other, line)
            }
            b"while" => {
                let test = self.test();
                Node::While(Box::new(test), Box::new(self.body()))
            }
            b"repeat" => {
                let body = self.body();
                let test = if self.accept_word(b"while") { self.maybe() } else { None };
                Expr::repeated(body, test, line)
            }
            b"for" => {
                let targets = self.test();
                let list = if self.accept(Class::In) { self.maybe() } else { None };
                let test = self.clause();
                walked(targets, list, test, self.body(), line)
            }
            b"switch" => self.choices(line),
            b"do" => self.attempt(),
            b"defer" => Node::Body(vec![self.body()]),
            b"return" => Node::Return(self.maybe().map(Box::new)),
            b"throw" => {
                let value = self.maybe();
                thrown(value, line, self.line)
            }
            _ => {
                let header = self.header();
                let mut expr = self.expr(header, line);
                expr.swift_flags = match word {
                    b"enum" => SWIFT_ENUM,
                    b"protocol" | b"extension" => SWIFT_OPEN_MEMBERS,
                    _ => 0,
                };
                return expr;
            }
        };
        self.expr(node, line)
    }

    /// `a: A = b, c = d { ... }`, after `let` or `var`.
    fn properties(&mut self) -> Node {
        let mut items = Vec::new();
        loop {
            if let Some(binding) = self.maybe() {
                let code = self.code();
                items.extend(property(binding, code, self.line));
            }
            if !self.accept(Class::Comma) {
                return Node::Body(items);
            }
        }
    }

    fn code(&mut self) -> Option<Code> {
        match self.class() {
            Some(Class::Open(Bracket::Accessors)) => self.block(Bracket::Accessors).map(Code::Accessors),
            _ => self.block(Bracket::Block).map(Code::Block),
        }
    }

    /// `Name<T>: Base { ... }`
    fn header(&mut self) -> Node {
        let name = (self.class() == Some(Class::Declared)).then(|| self.bump());
        let mut bases = Vec::new();
        while matches!(self.class(), Some(Class::Bounds | Class::Colon | Class::Comma | Class::Type)) {
            let line = self.here();
            if self.class() == Some(Class::Type) {
                bases.push(kind(self.text(), line));
            }
            self.bump();
        }
        header(name, bases, self.block(Bracket::Members).unwrap_or_default())
    }

    /// The name of a function and what follows it.
    fn routine(&mut self, line: u32) -> Node {
        let name = if self.class() == Some(Class::Routine) { self.bump() } else { b"" };
        let (mut params, mut result) = (Vec::new(), None);
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => params.append(&mut self.params()),
                Some(Class::Result) => result = Some(self.bump()),
                Some(Class::Bounds | Class::Modifier) => {
                    self.bump();
                }
                _ => break,
            }
        }
        if self.accept(Class::Assign) {
            self.maybe();
        }
        let code = self.code();
        routine(name, params, result, code, line, self.line)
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
                    assign(op, left, right)
                }
                Class::Choice if CHOICE >= least => {
                    self.bump();
                    let chosen = self.expression(ANY);
                    self.accept(Class::Otherwise);
                    let other = self.expression(CHOICE);
                    Expr::choice(left, chosen, other)
                }
                Class::Infix(level) if power(level) >= least => {
                    self.bump();
                    let right = self.expression(power(level) + u8::from(level != Level::Fallback));
                    Expr::infix(left, right)
                }
                Class::Postfix => {
                    let op = self.bump();
                    left.marked(op, line, self.line)
                }
                Class::Kind => {
                    let of = self.bump();
                    typed(left, of, self.line)
                }
                Class::Dot => {
                    self.bump();
                    let at = self.here();
                    if self.class() == Some(Class::Name) { member(left, self.bump(), at) } else { left }
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Closure | Bracket::Taking) => {
                    let closure = self.closure();
                    trailed(left, closure)
                }
                Class::Label => {
                    let (label, at) = (self.bump(), self.here());
                    let closes = matches!(self.class(), Some(Class::Open(Bracket::Closure | Bracket::Taking)));
                    let closure = closes.then(|| self.closure());
                    trailed(left, argument(label, closure, at))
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

    fn closure(&mut self) -> Expr {
        let line = self.here();
        let (mut captures, mut params) = (Vec::new(), Vec::new());
        let taking = self.class() == Some(Class::Open(Bracket::Taking));
        self.bump();
        while taking && !matches!(self.class(), None | Some(Class::Close(_))) && !self.accept(Class::In) {
            let at = self.here();
            match self.class() {
                Some(Class::Open(Bracket::Captures)) => captures.append(&mut self.items(Bracket::Captures)),
                Some(Class::Open(Bracket::Params)) => params.append(&mut self.params()),
                Some(Class::Attribute) => drop(self.attribute()),
                Some(Class::Declared) => params.push(Expr::declared(bare(self.bump()), at)),
                _ => self.at += 1,
            }
        }
        let body = self.lines();
        self.accept(Class::Close(if taking { Bracket::Taking } else { Bracket::Closure }));
        closure(captures, params, body, line, self.line)
    }

    fn string(&mut self) -> Node {
        let mut parts = Vec::new();
        self.bump();
        while !self.accept(Class::Unquote) && self.class().is_some() {
            if self.class() == Some(Class::Open(Bracket::Code)) {
                parts.append(&mut self.items(Bracket::Code));
            } else {
                self.at += 1;
            }
        }
        Node::Merge(parts)
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Name | Class::Implicit) => name(self.bump()),
            Some(Class::Declared) => return Expr::declared(bare(self.bump()), line),
            Some(Class::Selector) => return selector(self.bump(), line),
            Some(Class::Quote) => self.string(),
            Some(Class::Prefix) => {
                self.bump();
                return self.expression(PREFIX).marked(b"", line, self.line);
            }
            Some(Class::Open(Bracket::Closure | Bracket::Taking)) => return self.closure(),
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            Some(Class::Open(bracket)) => Node::Merge(self.items(bracket)),
            Some(Class::Inline) => match self.bump() {
                b"if" => self.branches(),
                b"switch" => self.choices(line),
                _ => self.attempt(),
            },
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }
}
