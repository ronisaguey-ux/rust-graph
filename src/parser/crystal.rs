//! Crystal from tokens: one expression parser over the precedence table of
//! Crystal's own parser.
//!
//! `crystal_tokens` has decided what every token is where it stands, so nothing
//! here looks at a blank. What the tree means is in `crystal_record.rs`;
//! `src/deep_facts/crystal.rs` builds the same tree off the CST.

use super::crystal_tree::{field, hole, label, unquoted, Expr, Node};
use super::fortran::MAX_DEPTH;
use crate::lexer::crystal_scan::Level;
use crate::lexer::crystal_tokens::{Bracket, Class};

/// How tightly what is no infix operator holds, among the levels of `power`.
const MODIFIER: u8 = 0;
const ASSIGN: u8 = 1;
const SEQUENCE: u8 = 2;
const ARGUMENT: u8 = 4;
const TYPED: u8 = 6;
const VALUE: u8 = 7;
const TERNARY: u8 = 8;
const PREFIX: u8 = 19;

/// How tightly an operator holds its sides, and whether it groups to the right.
fn power(level: Level) -> (u8, bool) {
    match level {
        Level::Assign => (ASSIGN, true),
        Level::Pair => (5, true),
        Level::Arrow => (VALUE, true),
        Level::Range => (9, false),
        Level::Or => (10, false),
        Level::And => (11, false),
        Level::Equal => (12, false),
        Level::Compare => (13, false),
        Level::Either => (14, false),
        Level::Both => (15, false),
        Level::Shift => (16, false),
        Level::Plus => (17, false),
        Level::Times => (18, false),
        Level::Power => (20, true),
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

    fn accept(&mut self, class: Class) -> bool {
        let found = self.class() == Some(class);
        if found {
            self.bump();
        }
        found
    }

    fn accept_word(&mut self, word: &[u8]) -> bool {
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
                b"end" | b"else" | b"elsif" | b"when" | b"in" | b"then" | b"rescue" | b"ensure" | b"do" | b"of" | b"forall" | b"yield"
            ),
            Some(Class::Name | Class::Constant | Class::Number | Class::Instance | Class::Shared | Class::Symbol) => true,
            Some(Class::Text | Class::Regex | Class::Broken | Class::StringOpen | Class::Stem | Class::Label) => true,
            Some(Class::Implicit | Class::Global | Class::Prefix | Class::Proc | Class::Declare) => true,
            Some(Class::Open(bracket)) => matches!(
                bracket,
                Bracket::Group | Bracket::Array | Bracket::Tuple | Bracket::Macro | Bracket::Choice | Bracket::Inner
            ),
            _ => false,
        }
    }

    /// The statements or the items up to the bracket or the keyword that ends
    /// them, which is left standing.
    fn list(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Annotation)) => {
                    self.nested(|reader| {
                        reader.items(Bracket::Annotation);
                        Expr::nothing(reader.line, reader.line)
                    });
                }
                _ if self.starts() => items.push(self.expression(MODIFIER)),
                Some(Class::Keyword) if self.text() == b"then" => self.at += 1,
                None | Some(Class::Keyword | Class::Close(_) | Class::Open(Bracket::Chosen)) => return items,
                _ => self.at += 1,
            }
        }
    }

    /// What stands in a bracket, from its opening token on.
    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.bump();
        let items = self.list();
        self.accept(Class::Close(bracket));
        items
    }

    fn body(&mut self, line: u32) -> Expr {
        let items = self.list();
        self.expr(Node::Body(items), line)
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
                Class::Modifier if least == MODIFIER => {
                    let word = self.bump();
                    let test = self.value();
                    Expr::modified(left, word, test)
                }
                Class::Infix(level) if power(level).0 >= least => {
                    let op = self.bump();
                    let (power, right) = power(level);
                    let side = self.expression(if right { power } else { power + 1 });
                    Expr::infix(op, left, side)
                }
                Class::BareComma if SEQUENCE >= least => {
                    self.bump();
                    let side = self.expression(SEQUENCE + 1);
                    Expr::comma(left, side)
                }
                Class::Named if ARGUMENT >= least => {
                    self.bump();
                    let value = self.expression(ARGUMENT);
                    Expr::named(left, value)
                }
                Class::Typed if TYPED >= least => {
                    self.bump();
                    self.expression(TYPED + 1);
                    self.expr(Node::Typed(Box::new(left)), line)
                }
                Class::Question if TERNARY >= least => {
                    self.bump();
                    let then = self.value();
                    self.accept(Class::Otherwise);
                    let other = self.value();
                    self.expr(Node::Merge(vec![left, then, other]), line)
                }
                Class::Keyword if self.text() == b"of" => {
                    self.bump();
                    self.expression(VALUE);
                    if self.accept(Class::Infix(Level::Pair)) {
                        self.expression(VALUE);
                    }
                    left
                }
                Class::Postfix | Class::Text => {
                    self.bump();
                    left
                }
                Class::Dot => {
                    let path = self.bump() == b"::";
                    let field = self.field();
                    Expr::member(left, field, path)
                }
                Class::Argument => {
                    self.bump();
                    let args = self.arguments();
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Index) => {
                    let inner = self.items(Bracket::Index);
                    self.expr(Node::Index(Box::new(left), inner), line)
                }
                Class::Open(Bracket::Block) => {
                    self.bump();
                    let params = self.params();
                    let body = self.body(line);
                    self.accept(Class::Close(Bracket::Block));
                    Expr::block(left, params, body, self.line)
                }
                Class::Open(Bracket::Tuple) => {
                    let mut items = self.items(Bracket::Tuple);
                    items.insert(0, left);
                    self.expr(Node::Merge(items), line)
                }
                Class::Open(Bracket::Glued) => {
                    let items = self.items(Bracket::Glued);
                    Expr::glued(left, &hole(&items), items, self.line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// What may assign and is never a list without brackets.
    fn value(&mut self) -> Expr {
        let left = self.expression(ARGUMENT);
        if self.class() != Some(Class::Infix(Level::Assign)) {
            return left;
        }
        let op = self.bump();
        let right = self.nested(Self::value);
        Expr::infix(op, left, right)
    }

    fn arguments(&mut self) -> Vec<Expr> {
        let mut args = vec![self.value()];
        while matches!(self.class(), Some(Class::Comma | Class::BareComma)) {
            self.bump();
            if self.starts() {
                args.push(self.value());
            }
        }
        args
    }

    /// `|a, b|`, when it is there.
    fn params(&mut self) -> Vec<Expr> {
        match self.class() {
            Some(Class::Open(Bracket::Params)) => self.items(Bracket::Params),
            _ => Vec::new(),
        }
    }

    fn field(&mut self) -> Expr {
        let line = self.here();
        match self.class() {
            Some(Class::Open(Bracket::Index)) => {
                let items = self.items(Bracket::Index);
                self.expr(Node::Merge(items), line)
            }
            _ => self.operand(),
        }
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        let Some(class) = self.class().filter(|_| self.starts()) else { return self.expr(Node::Constant, line) };
        match class {
            Class::Open(Bracket::Group) => {
                let items = self.items(Bracket::Group);
                return Expr::group(items, line, self.line);
            }
            Class::Open(bracket @ (Bracket::Array | Bracket::Tuple)) => {
                let items = self.items(bracket);
                return self.expr(Node::Merge(items), line);
            }
            Class::Open(_) => {
                let items = self.items(Bracket::Macro);
                let name = self.expr(Node::Written(hole(&items), items), line);
                return self.written(name);
            }
            _ => {}
        }
        let text = self.bump();
        let node = match class {
            Class::Name => Node::Name(String::from_utf8_lossy(text).into_owned()),
            Class::Instance | Class::Shared => field(text),
            Class::Stem => {
                let name = self.expr(Node::Written(String::from_utf8_lossy(text).into_owned(), Vec::new()), line);
                return self.written(name);
            }
            Class::Text => unquoted(text),
            // `f(out x)` stores into `x`.
            Class::Prefix if text == b"out" => {
                let target = self.expression(PREFIX);
                Node::Assign(Box::new(target), Box::new(Expr::nothing(line, line)), false)
            }
            Class::Prefix => Node::Merge(vec![self.expression(PREFIX)]),
            Class::Label => Node::Label(label(text), Box::new(self.expression(ARGUMENT))),
            Class::Implicit => {
                let field = self.nested(Self::field);
                return Expr::member(Expr::nothing(line, line), field, false);
            }
            Class::Global => return self.nested(Self::field),
            _ => Node::Constant,
        };
        self.expr(node, line)
    }

    /// The rest of a name that a macro writes: `get_{{name}}_id`.
    fn written(&mut self, mut name: Expr) -> Expr {
        loop {
            name = match self.class() {
                Some(Class::Open(Bracket::Glued)) => {
                    let items = self.items(Bracket::Glued);
                    Expr::glued(name, &hole(&items), items, self.line)
                }
                Some(Class::Tail) => {
                    let text = String::from_utf8_lossy(self.bump());
                    Expr::glued(name, &text, Vec::new(), self.line)
                }
                _ => return name,
            };
        }
    }

    /// What `read` reads one level down: `a = b = c`.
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
}
