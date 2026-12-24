//! Haskell from tokens: the lines of a block, and flat expressions.
//!
//! `haskell_tokens` has decided what every token is where it stands and where
//! blocks open and close, so nothing here looks at a column. What the tree means
//! is in `haskell_record.rs`; `src/deep_facts/haskell.rs` builds the same tree
//! off the CST.

use super::fortran::MAX_DEPTH;
use super::haskell_record::Writer;
use super::haskell_tree::{Arm, Clause, Expr, Imported, Node, Piece};
use super::Parser;
use crate::lexer::haskell_tokens::{Bracket, Class, Cutter};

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

    fn opens(&self, bracket: Bracket) -> bool {
        self.class() == Some(Class::Open(bracket))
    }

    /// The lines up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.accept(Class::Semicolon) {
                continue;
            }
            let at = self.at;
            items.push(self.declaration());
            if self.at == at {
                self.bump();
            }
        }
        items
    }

    /// The parts of a block that `;` separates.
    fn block<T>(&mut self, mut part: impl FnMut(&mut Self) -> T) -> Vec<T> {
        let mut parts = Vec::new();
        if !self.accept(Class::Open(Bracket::Block)) {
            return parts;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let at = self.at;
            if !self.accept(Class::Semicolon) {
                parts.push(part(self));
            }
            if self.at == at {
                self.bump();
            }
        }
        self.accept(Class::Close(Bracket::Block));
        parts
    }

    /// The lines after a `where`, if there is one.
    fn inner(&mut self) -> Vec<Expr> {
        match self.accept_word(b"where") {
            true => self.block(Self::declaration),
            false => Vec::new(),
        }
    }

    fn declaration(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let found = self.equation(line);
        self.depth -= 1;
        found
    }

    /// `a, b`
    fn heads(&mut self) -> Vec<Expr> {
        let mut heads = vec![self.expression()];
        while self.accept(Class::Comma) {
            heads.push(self.expression());
        }
        heads
    }

    fn equation(&mut self, line: u32) -> Expr {
        let heads = self.heads();
        let typed = self.annotation();
        let mut arms = Vec::new();
        loop {
            if self.accept(Class::Equals) {
                arms.push(Arm { tests: Vec::new(), value: self.typed() });
            } else if self.class() == Some(Class::Bar) {
                arms.push(self.guarded());
            } else {
                break;
            }
        }
        let inner = self.inner();
        Expr::equation(heads, typed, Clause { head: None, arms, inner }, line, self.line)
    }

    fn alternative(&mut self) -> Clause {
        let (head, mut arms) = (Some(self.typed()), Vec::new());
        if self.accept(Class::Arrow) {
            arms.push(Arm { tests: Vec::new(), value: self.typed() });
        }
        while self.class() == Some(Class::Bar) {
            arms.push(self.guarded());
        }
        Clause { head, arms, inner: self.inner() }
    }

    /// `| a, b <- c = d`
    fn guarded(&mut self) -> Arm {
        self.bump();
        let mut tests = vec![self.statement()];
        while self.accept(Class::Comma) {
            tests.push(self.statement());
        }
        if !self.accept(Class::Equals) {
            self.accept(Class::Arrow);
        }
        Arm { tests, value: self.typed() }
    }

    fn statement(&mut self) -> Expr {
        let left = self.typed();
        let right = self.accept(Class::LeftArrow).then(|| self.typed());
        Expr::statement(left, right)
    }

    fn typed(&mut self) -> Expr {
        let value = self.expression();
        self.annotation();
        value
    }

    fn annotation(&mut self) -> bool {
        let found = self.accept(Class::Colons);
        if found {
            self.kind();
        }
        found
    }

    fn starts_type(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => matches!(self.text(), b"forall" | b"\xe2\x88\x80"),
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::List | Bracket::Record),
            class => matches!(
                class,
                Some(
                    Class::Name | Class::Constructor | Class::Constant | Class::Operator | Class::Prefix | Class::As | Class::TypeAt
                        | Class::Arrow | Class::DoubleArrow | Class::Colons
                )
            ),
        }
    }

    /// A type: a chain, with its marks as operators.
    fn kind(&mut self) -> Expr {
        let (line, mut pieces) = (self.here(), Vec::new());
        while self.starts_type() {
            let at = self.here();
            let mark = match self.class() {
                Some(Class::Arrow) => "->",
                Some(Class::DoubleArrow) => "=>",
                Some(Class::Colons) => "::",
                Some(Class::Keyword) => "forall",
                _ => {
                    pieces.push(self.piece());
                    continue;
                }
            };
            self.bump();
            pieces.push(Piece::Value(Expr::operator(mark.as_bytes(), at)));
        }
        Expr::chain(pieces, line, self.line)
    }

    fn starts(&self) -> bool {
        match self.class() {
            // `M.do` is one word.
            Some(Class::Keyword) => matches!(self.text(), b"proc" | b"let" | b"if" | b"case" | b"rec") || self.text().ends_with(b"do"),
            Some(Class::Open(bracket)) => bracket != Bracket::Block,
            class => matches!(
                class,
                Some(
                    Class::Name | Class::Constructor | Class::Constant | Class::Operator | Class::Prefix | Class::As | Class::TypeAt
                        | Class::Lambda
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
        Expr::chain(pieces, line, self.line)
    }

    fn piece(&mut self) -> Piece {
        let line = self.here();
        let node = match self.class() {
            Some(Class::Name | Class::Constructor) => return Piece::Value(Expr::name(self.bump(), line)),
            Some(Class::Operator) => return Piece::Value(Expr::operator(self.bump(), line)),
            Some(Class::Open(Bracket::Record)) => return Piece::Fields(Node::fields(self.items(Bracket::Record))),
            Some(Class::Open(_)) => return Piece::Value(self.bracket()),
            Some(Class::Prefix | Class::As | Class::TypeAt) => {
                let class = self.class();
                self.bump();
                return match class {
                    Some(Class::As) => Piece::As,
                    Some(Class::TypeAt) => Piece::TypeAt,
                    _ => Piece::Other,
                };
            }
            Some(Class::Lambda) => {
                self.bump();
                match self.class() == Some(Class::Keyword) && self.text().starts_with(b"case") {
                    true => {
                        self.bump();
                        Node::Cases(self.block(Self::alternative))
                    }
                    false => self.lambda(),
                }
            }
            Some(Class::Keyword) => self.keyword(),
            _ => {
                self.bump();
                Node::Constant
            }
        };
        Piece::Value(Expr::new(node, line, self.line))
    }

    fn lambda(&mut self) -> Node {
        let params = self.expression();
        self.accept(Class::Arrow);
        Node::Lambda(Box::new(params), Box::new(self.typed()))
    }

    fn keyword(&mut self) -> Node {
        match self.bump() {
            b"proc" => self.lambda(),
            b"let" => {
                let items = self.block(Self::declaration);
                let body = self.accept_word(b"in").then(|| Box::new(self.typed()));
                Node::Let(items, body)
            }
            b"if" if self.opens(Bracket::Block) => Node::If(self.block(Self::guarded)),
            b"if" => {
                let test = self.typed();
                self.accept(Class::Semicolon);
                self.accept_word(b"then");
                let first = Arm { tests: vec![test], value: self.typed() };
                let semicolon = self.class() == Some(Class::Semicolon);
                self.at += usize::from(semicolon);
                let other = self.accept_word(b"else");
                self.at -= usize::from(semicolon && !other);
                let other = other.then(|| Arm { tests: Vec::new(), value: self.typed() });
                Node::If([first].into_iter().chain(other).collect())
            }
            b"case" => {
                let of = self.typed();
                self.accept_word(b"of");
                Node::Case(Box::new(of), self.block(Self::alternative))
            }
            _ => Node::Do(self.block(Self::statement)),
        }
    }

    fn bracket(&mut self) -> Expr {
        let line = self.here();
        let Some(Class::Open(bracket)) = self.class() else { return Expr::nothing(line, line) };
        let node = Node::group(self.items(bracket), bracket == Bracket::List);
        Expr::new(node, line, self.line)
    }

    /// What stands in a bracket, from its opening token on.
    fn items(&mut self, bracket: Bracket) -> Vec<Piece> {
        self.bump();
        let mut pieces = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let line = self.here();
            if self.starts() {
                pieces.push(Piece::Value(self.expression()));
                continue;
            }
            if self.opens(Bracket::Block) {
                pieces.extend(self.block(Self::declaration).into_iter().map(Piece::Value));
                continue;
            }
            if self.annotation() {
                continue;
            }
            pieces.push(match self.class() {
                Some(Class::Dots) => Piece::Value(Expr::new(Node::All, line, line)),
                Some(Class::Comma) => Piece::Comma,
                Some(Class::Bar) => Piece::Bar,
                Some(Class::Arrow) => Piece::Arrow,
                Some(Class::LeftArrow) => Piece::LeftArrow,
                Some(Class::Keyword) if self.is_word(b"module") => Piece::Shown,
                _ => Piece::Other,
            });
            self.bump();
        }
        self.accept(Class::Close(bracket));
        pieces
    }
}
