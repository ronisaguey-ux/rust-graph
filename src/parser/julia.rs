//! Julia from tokens: one expression parser over the precedence table of
//! Julia's own parser.
//!
//! `julia_tokens` has decided what every token is where it stands, so nothing
//! here looks at a blank. What the tree means is in `julia_record.rs`;
//! `src/deep_facts/julia.rs` builds the same tree off the CST.

use super::fortran::MAX_DEPTH;
use super::julia_tree::{named, unquoted, Expr, Node};
use crate::lexer::julia_operators::Level;
use crate::lexer::julia_tokens::{Bracket, Class};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ASSIGN: u8 = 1;
const COMMA: u8 = 2;
const SPLAT: u8 = 3;
const PAIR: u8 = 4;
const TERNARY: u8 = 5;
const COMPARE: u8 = 9;
const PREFIX: u8 = 16;
const COEFFICIENT: u8 = 17;
const WHERE: u8 = 19;
const LAMBDA: u8 = 20;
const TYPED: u8 = 21;

/// How tightly an operator holds its sides, and whether it groups to the right.
fn power(level: Level) -> (u8, bool) {
    match level {
        Level::Assign => (ASSIGN, true),
        Level::Pair => (PAIR, true),
        Level::Arrow => (6, true),
        Level::Or => (7, true),
        Level::And => (8, true),
        Level::Compare => (COMPARE, false),
        Level::Pipe => (10, false),
        Level::Colon => (11, false),
        Level::Plus => (12, false),
        Level::Times => (13, false),
        Level::Rational => (14, false),
        Level::Shift => (15, false),
        Level::Power => (18, true),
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

    fn is_keyword(&self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text() == word
    }

    fn bump(&mut self) -> &'a [u8] {
        let text = self.text();
        if let Some(token) = self.toks.get(self.at) {
            self.line = token.line + text.iter().filter(|byte| **byte == b'\n').count() as u32;
            self.at += 1;
        }
        text
    }

    fn accept(&mut self, word: &[u8]) -> bool {
        let found = self.is_keyword(word);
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
            Some(Class::Keyword) => !matches!(
                self.text(),
                b"end" | b"else" | b"elseif" | b"catch" | b"finally" | b"do" | b"type" | b"as" | b"outer"
            ),
            Some(Class::Name | Class::Symbol | Class::Constant | Class::Number | Class::Coefficient | Class::Text) => true,
            Some(Class::Broken | Class::MacroName | Class::Prefix | Class::Typed | Class::Quote | Class::Dollar) => true,
            Some(Class::StringOpen | Class::Open(_)) => true,
            _ => false,
        }
    }

    /// The next statement of the file or the block around it: `None` where a
    /// keyword ends the block, or nothing can start.
    fn statement(&mut self) -> Option<Expr> {
        while matches!(self.class(), Some(Class::Newline | Class::Semicolon)) {
            self.bump();
        }
        self.starts().then(|| self.expression(ASSIGN))
    }

    /// The statements up to the keyword that ends them, which is left standing.
    fn block(&mut self, line: u32) -> Expr {
        let mut items = Vec::new();
        loop {
            match self.statement() {
                Some(item) => items.push(item),
                None if matches!(self.class(), None | Some(Class::Keyword)) => return self.expr(Node::Block(items), line),
                None => self.at += 1,
            }
        }
    }

    fn body(&mut self, line: u32) -> Box<Expr> {
        let body = self.block(line);
        self.accept(b"end");
        Box::new(body)
    }

    fn expression(&mut self, least: u8) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return self.expr(Node::Constant, line);
        }
        self.depth += 1;
        let mut left = self.operand();
        while let Some(class) = self.class() {
            left = match class {
                Class::Infix(level) if power(level).0 >= least => {
                    let op = self.bump();
                    let (power, right) = power(level);
                    let side = self.expression(if right { power } else { power + 1 });
                    Expr::infix(op, left, side)
                }
                Class::BareComma if COMMA >= least => {
                    self.bump();
                    let side = self.expression(COMMA + 1);
                    Expr::comma(left, side)
                }
                Class::LastComma if COMMA >= least => {
                    self.bump();
                    self.expr(Node::Tuple(vec![left]), line)
                }
                Class::Splat if SPLAT >= least => {
                    self.bump();
                    left
                }
                Class::Question if TERNARY >= least => {
                    self.bump();
                    let then = self.expression(ASSIGN);
                    if self.class() == Some(Class::Otherwise) {
                        self.bump();
                    }
                    let other = self.value();
                    self.expr(Node::Merge(vec![left, then, other]), line)
                }
                Class::Where if WHERE >= least => {
                    self.bump();
                    self.expression(COMPARE);
                    self.expr(Node::Where(Box::new(left)), line)
                }
                Class::Lambda if LAMBDA >= least => {
                    self.bump();
                    let body = self.value();
                    self.expr(Node::Lambda(Box::new(left), Box::new(body)), line)
                }
                Class::Typed if TYPED >= least => {
                    self.bump();
                    let of = self.expression(TYPED + 1);
                    self.expr(Node::Typed(Some(Box::new(left)), Box::new(of)), line)
                }
                Class::Dot => {
                    self.bump();
                    match self.class() {
                        Some(Class::Open(Bracket::Call)) => self.applied(left, Bracket::Call),
                        _ => {
                            let field = self.field();
                            Expr::member(left, field)
                        }
                    }
                }
                Class::Open(bracket @ (Bracket::Call | Bracket::Index | Bracket::Curly)) => self.applied(left, bracket),
                Class::Keyword if self.text() == b"do" => {
                    self.bump();
                    if self.starts() {
                        self.expression(ASSIGN);
                    }
                    let body = self.body(line);
                    self.expr(Node::Do(Box::new(left), body), line)
                }
                Class::Adjoint => {
                    self.bump();
                    left
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// What may assign and is never a tuple without parentheses.
    fn value(&mut self) -> Expr {
        let left = self.expression(PAIR);
        if self.class() != Some(Class::Infix(Level::Assign)) {
            return left;
        }
        let op = self.bump();
        let right = self.nested(Self::value);
        Expr::infix(op, left, right)
    }

    /// `f(...)`, `x[...]`, `T{...}`
    fn applied(&mut self, left: Expr, bracket: Bracket) -> Expr {
        let line = left.line;
        let items = self.items(bracket);
        match bracket {
            Bracket::Index => self.expr(Node::Index(Box::new(left), items), line),
            Bracket::Curly => self.expr(Node::Curly(Box::new(left), items), line),
            _ => Expr::call(left, items, self.line),
        }
    }

    /// What stands in a bracket, from its opening token on. The clauses of a
    /// comprehension belong to the item before them.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.bump();
        let mut items: Vec<Expr> = Vec::new();
        while let Some(class) = self.class() {
            match class {
                Class::Close(_) => {
                    if class == Class::Close(bracket) {
                        self.bump();
                    }
                    break;
                }
                Class::Clause => {
                    let mut parts: Vec<Expr> = items.pop().into_iter().collect();
                    let line = parts.first().map_or_else(|| self.here(), |part| part.line);
                    self.clause(&mut parts);
                    items.push(self.expr(Node::Merge(parts), line));
                }
                _ if self.starts() => items.push(self.expression(ASSIGN)),
                // A block that ends here holds a bracket that never closed.
                Class::Keyword => break,
                _ => self.at += 1,
            }
        }
        items
    }

    fn clause(&mut self, parts: &mut Vec<Expr>) {
        if self.bump() == b"if" {
            return parts.push(self.expression(ASSIGN));
        }
        for (target, over) in self.iterations(Class::Comma) {
            parts.push(target);
            parts.push(over);
        }
    }

    /// `i in xs, j = 1:n`, from after the `for`.
    fn iterations(&mut self, comma: Class) -> Vec<(Expr, Expr)> {
        let mut found = Vec::new();
        loop {
            self.accept(b"outer");
            let target = self.expression(PAIR);
            let over = if self.class() == Some(Class::Infix(Level::Assign)) {
                self.bump();
                Some(self.expression(PAIR))
            } else {
                None
            };
            found.push(Expr::iteration(target, over));
            if self.class() != Some(comma) {
                return found;
            }
            self.bump();
        }
    }

    fn field(&mut self) -> Expr {
        let line = self.here();
        match self.class() {
            Some(Class::Name | Class::Symbol) => {
                let node = named(self.bump());
                self.expr(node, line)
            }
            Some(Class::MacroName | Class::Quote | Class::Dollar | Class::Text) => self.operand(),
            _ => self.expr(Node::Constant, line),
        }
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        let Some(class) = self.class() else { return self.expr(Node::Constant, line) };
        if !self.starts() {
            return self.expr(Node::Constant, line);
        }
        if let Class::Open(bracket) = class {
            let items = self.items(bracket);
            let node = if bracket == Bracket::Group { Node::Tuple(items) } else { Node::Merge(items) };
            return self.expr(node, line);
        }
        let text = self.bump();
        let node = match class {
            Class::Name => named(text),
            Class::Text => unquoted(text),
            Class::Prefix => Node::Merge(vec![self.expression(PREFIX)]),
            Class::Coefficient => Node::Merge(vec![self.expression(COEFFICIENT)]),
            Class::Typed => Node::Typed(None, Box::new(self.expression(TYPED + 1))),
            Class::MacroName => {
                let mut args = Vec::new();
                while self.class() == Some(Class::Argument) {
                    self.bump();
                    args.push(self.expression(ASSIGN));
                }
                Node::Macro(String::from_utf8_lossy(text).into_owned(), args)
            }
            Class::Quote => return self.nested(Self::operand),
            Class::Dollar => Node::Interpolated(Box::new(self.nested(Self::operand))),
            Class::StringOpen => Node::Merge(self.string()),
            _ => Node::Constant,
        };
        self.expr(node, line)
    }

    /// What `read` reads one level down: `a = b = c`, `$:x`.
    fn nested(&mut self, read: fn(&mut Self) -> Expr) -> Expr {
        if self.depth >= MAX_DEPTH {
            let line = self.here();
            self.bump();
            return self.expr(Node::Constant, line);
        }
        self.depth += 1;
        let inner = read(self);
        self.depth -= 1;
        inner
    }

    /// The code in a string, from after its opening quote.
    fn string(&mut self) -> Vec<Expr> {
        let mut parts = Vec::new();
        while let Some(class) = self.class() {
            let line = self.here();
            match class {
                Class::Open(Bracket::Field) => parts.append(&mut self.items(Bracket::Field)),
                Class::StringName => {
                    let name = named(&self.bump()[1..]);
                    parts.push(self.expr(name, line));
                }
                Class::StringClose => {
                    self.bump();
                    break;
                }
                _ => {
                    self.bump();
                }
            }
        }
        parts
    }
}
