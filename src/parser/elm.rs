//! Elm from tokens: the lines of a block, and flat expressions.
//!
//! `elm_tokens` has decided what every token is where it stands and where
//! blocks open and close, so nothing here looks at a column. The tree is built
//! with `elm_tree.rs`; `src/deep_facts/elm.rs` builds the same one off the CST.

use super::elm_tree::{alternative, branches, equation, expression, group, import, module, record, Item, Piece};
use super::fortran::MAX_DEPTH;
use super::haskell_record::Writer;
use super::haskell_tree::{Clause, Expr, Node};
use std::cell::RefCell;

use super::Parser;
use crate::lexer::elm_tokens::{Bracket, Class, Cutter};

thread_local! {
    static CUTTER: RefCell<Cutter> = RefCell::new(Cutter::default());
    static TOKS: RefCell<Vec<Token>> = const { RefCell::new(Vec::new()) };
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

impl Parser<'_> {
    pub(super) fn run_elm(&mut self) {
        let mut toks = TOKS.with(|buf| {
            let mut buf = buf.borrow_mut();
            buf.clear();
            buf.reserve(self.src.len() / 4);
            std::mem::take(&mut *buf)
        });
        let (mut start, mut line) = (0, 1);
        CUTTER.with(|cutter| {
            let mut cutter = cutter.borrow_mut();
            cutter.reset();
            while start < self.src.len() || cutter.owes() > 0 {
                let (class, end) = cutter.next(self.src, start);
                if !matches!(class, Class::Blank | Class::Comment) {
                    toks.push(Token { class, start, end, line });
                }
                if matches!(class, Class::Blank | Class::Comment | Class::Constant | Class::Broken) {
                    line += self.src[start..end].iter().filter(|byte| **byte == b'\n').count() as u32;
                }
                start = end;
            }
        });
        let mut reader = Reader { src: self.src, toks, at: 0, depth: 0, line: 1 };
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            items.append(&mut reader.lines());
            reader.at += 1;
        }
        let mut toks = reader.toks;
        toks.clear();
        TOKS.with(|buf| {
            *buf.borrow_mut() = toks;
        });
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &items);
    }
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
            let extra = if matches!(token.class, Class::Constant | Class::Broken) {
                text.iter().filter(|byte| **byte == b'\n').count() as u32
            } else {
                0
            };
            self.line = token.line + extra;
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
        let found = self.class() == Some(Class::Keyword) && self.text() == word;
        if found {
            self.bump();
        }
        found
    }

    /// The parts of a block, which is left standing at its end.
    fn parts<T>(&mut self, mut part: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let mut parts = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let at = self.at;
            if !self.accept(Class::Semicolon) {
                parts.push(part(self));
            }
            if self.at == at {
                self.bump();
            }
        }
        parts
    }

    fn block<T>(&mut self, part: impl FnMut(&mut Self) -> T) -> Vec<T> {
        if !self.accept(Class::Open(Bracket::Block)) {
            return Vec::new();
        }
        let parts = self.parts(part);
        self.accept(Class::Close(Bracket::Block));
        parts
    }

    fn lines(&mut self) -> Vec<Expr> {
        self.parts(Self::declaration)
    }

    fn declaration(&mut self) -> Expr {
        let line = self.here();
        let node = match (self.class(), self.text()) {
            (Some(Class::Modifier), _) | (Some(Class::Keyword), b"module") => {
                self.accept(Class::Modifier);
                self.bump();
                self.accept(Class::Constructor);
                if self.accept_word(b"where") {
                    self.bracket();
                }
                module(self.exposing())
            }
            (Some(Class::Keyword), b"import") => {
                self.bump();
                let of = self.constructor().unwrap_or_default();
                let alias = if self.accept_word(b"as") { self.constructor() } else { None };
                import(of, alias, self.exposing())
            }
            (Some(Class::Keyword), b"type") => {
                self.bump();
                let alias = self.accept_word(b"alias");
                let (head, mut made) = (self.kind(), Vec::new());
                if self.accept(Class::Equals) {
                    made.push(self.kind());
                    while self.accept(Class::Bar) {
                        made.push(self.kind());
                    }
                }
                // `type alias A = B` is a name for what is there.
                made.retain(|_| !alias);
                return Expr::data(&head, &made, &[], line, self.line);
            }
            (Some(Class::Keyword), b"port") => {
                self.bump();
                let name = self.expression();
                self.annotation();
                self.assigned();
                return Expr::foreign(vec![name], line, self.line);
            }
            (Some(Class::Keyword), b"infix" | b"infixl" | b"infixr") => {
                self.bump();
                while matches!(self.class(), Some(Class::Name | Class::Constant | Class::Operator)) {
                    self.bump();
                }
                let head = (self.class() == Some(Class::Open(Bracket::Group))).then(|| self.bracket());
                let value = self.assigned();
                return equation(head, false, value, line, self.line);
            }
            _ => {
                let head = self.expression();
                let typed = self.annotation();
                let value = self.assigned();
                return equation(Some(head), typed, value, line, self.line);
            }
        };
        Expr::new(node, line, self.line)
    }

    fn constructor(&mut self) -> Option<String> {
        let found = self.class() == Some(Class::Constructor);
        found.then(|| String::from_utf8_lossy(self.bump()).into_owned())
    }

    fn exposing(&mut self) -> Option<Expr> {
        self.accept_word(b"exposing").then(|| self.bracket())
    }

    fn assigned(&mut self) -> Option<Expr> {
        self.accept(Class::Equals).then(|| self.expression())
    }

    fn annotation(&mut self) -> bool {
        let found = self.accept(Class::Colon);
        if found {
            self.kind();
        }
        found
    }

    /// A type: names and brackets.
    fn kind(&mut self) -> Expr {
        let (line, mut pieces) = (self.here(), Vec::new());
        while matches!(
            self.class(),
            Some(Class::Name | Class::Constructor | Class::Arrow | Class::Open(Bracket::Group | Bracket::Record))
        ) {
            if self.accept(Class::Arrow) {
                pieces.push(Piece::Other);
            } else {
                pieces.push(self.piece());
            }
        }
        expression(pieces, line, self.line)
    }

    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => matches!(self.text(), b"let" | b"if" | b"case" | b"as"),
            Some(Class::Open(bracket)) => bracket != Bracket::Block,
            class => matches!(
                class,
                Some(
                    Class::Name | Class::Constructor | Class::Constant | Class::Operator | Class::Minus | Class::Field | Class::Lambda
                )
            ),
        }
    }

    fn expression(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let mut pieces = Vec::new();
        while self.starts() {
            pieces.push(self.piece());
        }
        self.depth -= 1;
        expression(pieces, line, self.line)
    }

    fn piece(&mut self) -> Piece {
        let line = self.here();
        let node = match self.class() {
            Some(Class::Name | Class::Constructor) => return Piece::Value(Expr::name(self.bump(), line)),
            Some(Class::Operator) => return Piece::Value(Expr::operator(self.bump(), line)),
            Some(Class::Open(_)) => return Piece::Value(self.bracket()),
            Some(Class::Minus) => {
                self.bump();
                return Piece::Other;
            }
            Some(Class::Field) => {
                self.bump();
                return Piece::Field;
            }
            Some(Class::Lambda) => {
                self.bump();
                let params = self.expression();
                self.accept(Class::Arrow);
                Node::Lambda(Box::new(params), Box::new(self.expression()))
            }
            Some(Class::Keyword) => match self.bump() {
                b"let" => {
                    let items = self.block(Self::declaration);
                    self.accept_word(b"in");
                    Node::Let(items, Some(Box::new(self.expression())))
                }
                b"if" => self.branches(),
                b"case" => {
                    let of = self.expression();
                    self.accept_word(b"of");
                    Node::Case(Box::new(of), self.block(Self::alternative))
                }
                // `as`
                _ => {
                    let (named, line) = (self.class() == Some(Class::Name), self.here());
                    return if named { Piece::As(Expr::name(self.bump(), line)) } else { Piece::Other };
                }
            },
            _ => {
                self.bump();
                Node::Constant
            }
        };
        Piece::Value(Expr::new(node, line, self.line))
    }

    fn branches(&mut self) -> Node {
        let (mut arms, mut other) = (Vec::new(), None);
        loop {
            let test = self.expression();
            self.accept_word(b"then");
            arms.push((test, self.expression()));
            if !self.accept_word(b"else") {
                break;
            }
            if !self.accept(Class::ElseIf) {
                other = Some(self.expression());
                break;
            }
        }
        branches(arms, other)
    }

    fn alternative(&mut self) -> Clause {
        let head = self.expression();
        let value = self.accept(Class::Arrow).then(|| self.expression());
        alternative(head, value)
    }

    /// `(...)`, `[...]`, `{...}`
    fn bracket(&mut self) -> Expr {
        let line = self.here();
        let Some(Class::Open(bracket)) = self.class() else { return Expr::nothing(line, line) };
        self.bump();
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                items.push(Item::Value(self.expression()));
                continue;
            }
            items.push(match self.class() {
                Some(Class::Comma) => Item::Comma,
                Some(Class::Bar) => Item::Bar,
                Some(Class::Dots) => Item::All(self.here()),
                _ => Item::Other,
            });
            self.bump();
        }
        self.accept(Class::Close(bracket));
        let node = if bracket == Bracket::Record { record(items, line) } else { group(items) };
        Expr::new(node, line, self.line)
    }
}
