//! D from tokens: statements, and one expression parser over the precedence
//! table of the D specification.
//!
//! `d_tokens` has decided what every token is where it stands, so nothing here
//! looks ahead. What the tree means is in `d_record.rs`; `src/deep_facts/d.rs`
//! builds the same tree off the CST.

use super::d_record::{typed_routine, Writer};
use super::d_tree::{imported, name, routine_name, values, Expr, Node, Routine, Try, Type};
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::d_scan::Level;
use crate::lexer::d_tokens::{cut_code, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const PAIR: u8 = 0;
const VALUE: u8 = 2;
const CHOICE: u8 = 3;
const PREFIX: u8 = 13;
const NEW: u8 = 15;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Range => 1,
        Level::Either => 4,
        Level::Both => 5,
        Level::Or => 6,
        Level::Xor => 7,
        Level::And => 8,
        Level::Compare => 9,
        Level::Shift => 10,
        Level::Plus => 11,
        Level::Times => 12,
        Level::Power => 14,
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
    pub(super) fn run_d(&mut self) {
        let raw = cut_code(self.src);
        let mut toks = Vec::with_capacity(raw.len());
        let (mut line, mut pos) = (1u32, 0usize);
        for token in raw {
            let (ts, te) = (token.start as usize, token.end as usize);
            line += self.src[pos..ts].iter().filter(|byte| **byte == b'\n').count() as u32;
            let start_line = line;
            line += self.src[ts..te].iter().filter(|byte| **byte == b'\n').count() as u32;
            toks.push((token, start_line, line));
            pos = te;
        }
        line += self.src[pos..].iter().filter(|byte| **byte == b'\n').count() as u32;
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
        self.toks.get(self.at).map_or(b"", |(token, _, _)| &self.src[token.start as usize..token.end as usize])
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line, _)| *line)
    }

    fn bump(&mut self) -> &'a [u8] {
        let Some((token, _, end_line)) = self.toks.get(self.at) else {
            return b"";
        };
        let text = &self.src[token.start as usize..token.end as usize];
        self.line = *end_line;
        self.at += 1;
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
            Some(Class::Keyword) => self.text() == b"throw",
            Some(Class::Open(bracket)) => {
                matches!(bracket, Bracket::Group | Bracket::Array | Bracket::Fields | Bracket::Lambda | Bracket::Body)
            }
            Some(Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Prefix | Class::New | Class::NewClass) => true,
            class => matches!(class, Some(Class::Declared | Class::Routine | Class::Parameter)),
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                !matches!(self.text(), b"else" | b"catch" | b"finally" | b"in" | b"out" | b"case" | b"default")
            }
            Some(Class::Condition | Class::Open(Bracket::Block)) => true,
            _ => self.starts(),
        }
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if let Some(label) = self.label() {
                items.push(label);
            } else if self.begins() {
                items.push(self.statement());
            } else {
                self.at += 1;
            }
        }
        items
    }

    /// The statements in the bracket that opens here, if it does.
    fn block(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        if self.accept(Class::Open(bracket)) {
            items = self.lines();
            self.accept(Class::Close(bracket));
        }
        items
    }

    fn label(&mut self) -> Option<Expr> {
        let line = self.here();
        let values = if self.accept_word(b"case") {
            self.listed()
        } else if self.accept_word(b"default") {
            Vec::new()
        } else {
            return None;
        };
        self.accept(Class::Colon);
        Some(self.expr(Node::Case(values), line))
    }

    /// What a clause holds: a block or one statement.
    fn body(&mut self) -> Expr {
        let line = self.line;
        while self.accept(Class::Attribute) || self.label().is_some() {}
        if self.accept(Class::Colon) || self.accept(Class::Semicolon) || !self.begins() {
            return Expr::nothing(line, self.line);
        }
        let body = self.statement();
        self.accept(Class::Semicolon);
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
            Some(Class::Open(Bracket::Block)) => {
                let items = self.block(Bracket::Block);
                self.expr(Node::Body(items), line)
            }
            Some(Class::Condition) => {
                let node = self.branches(line);
                self.expr(node, line)
            }
            Some(Class::Keyword) if !self.starts() => {
                let node = self.keyword(line);
                self.expr(node, line)
            }
            _ => {
                let items = self.listed();
                Expr::list(items, true, line, self.line)
            }
        };
        self.depth -= 1;
        found
    }

    /// `a, b`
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

    /// What stands in a bracket, from its opening token on, with the items
    /// between each `;` apart.
    fn parts(&mut self, bracket: Bracket) -> Vec<Vec<Expr>> {
        let mut parts = vec![Vec::new()];
        if !self.accept(Class::Open(bracket)) {
            return parts;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.starts() {
                let item = self.expression(ANY);
                parts.last_mut().expect("there is a first part").push(item);
            } else {
                if self.class() == Some(Class::Semicolon) {
                    parts.push(Vec::new());
                }
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        parts
    }

    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.parts(bracket).into_iter().flatten().collect()
    }

    /// What an `if` or its like tests.
    fn test(&mut self) -> Expr {
        let line = self.here();
        let items = self.items(Bracket::Head);
        Expr::list(items, false, line, self.line)
    }

    /// `if (a) b; else if (c) d; else e;`, also with `version` and `debug`.
    fn branches(&mut self, line: u32) -> Node {
        let mut arms = Vec::new();
        loop {
            let test = match self.class() {
                Some(Class::Condition) => {
                    self.bump();
                    Expr::nothing(line, line)
                }
                _ => {
                    self.bump();
                    self.test()
                }
            };
            arms.push((Some(test), self.body()));
            if !self.accept_word(b"else") {
                break;
            }
            while self.accept(Class::Attribute) {}
            let again = self.class() == Some(Class::Condition) || self.class() == Some(Class::Keyword) && self.text() == b"if";
            if !again {
                arms.push((None, self.body()));
                break;
            }
        }
        Node::Branch(arms)
    }

    fn keyword(&mut self, line: u32) -> Node {
        if self.text() == b"if" {
            return self.branches(line);
        }
        match self.bump() {
            word if word.ends_with(b"import") => {
                let modules = self.listed();
                let names = self.accept(Class::Colon).then(|| self.listed());
                imported(word, &modules, names.as_deref())
            }
            b"module" => {
                self.listed();
                Node::Constant
            }
            b"struct" | b"class" | b"interface" | b"union" | b"template" => Node::Type(Box::new(self.header())),
            b"enum" => {
                let mut of = self.header();
                of.body = values(self.items(Bracket::Members));
                Node::Type(Box::new(of))
            }
            b"mixin" if self.starts() => Expr::made(self.expression(ANY), line).node,
            b"while" => {
                let test = self.test();
                Node::While(Box::new(test), Box::new(self.body()))
            }
            b"do" => {
                let body = self.body();
                let test = self.accept_word(b"while").then(|| self.test());
                Expr::repeated(body, test, line)
            }
            b"for" => {
                let head = self.parts(Bracket::Head);
                Expr::counted(head, self.body(), line)
            }
            b"foreach" | b"foreach_reverse" => {
                let head = self.parts(Bracket::Head);
                let targets = head[0].len();
                Expr::walked(head.into_iter().flatten().collect(), targets, self.body(), line)
            }
            b"switch" => {
                let of = self.test();
                let body = self.body();
                Expr::switched(of, body, line, self.line)
            }
            b"with" | b"synchronized" => {
                let of = Expr::new(Node::Merge(vec![self.test()]), line, line);
                Node::Body(vec![of, self.body()])
            }
            b"try" => {
                let mut found = Try { body: self.body(), handlers: Vec::new(), last: None };
                while self.accept_word(b"catch") {
                    let mut names = Vec::new();
                    self.items(Bracket::Head).iter().for_each(|item| item.names(&mut names));
                    found.handlers.push((names.pop(), self.body()));
                }
                found.last = self.accept_word(b"finally").then(|| self.body());
                Node::Try(Box::new(found))
            }
            b"return" => {
                let at = self.here();
                let items = self.listed();
                Node::Return((!items.is_empty()).then(|| Box::new(Expr::list(items, false, at, self.line))))
            }
            _ => Node::Constant,
        }
    }

    /// `Name(T) if (test) : Base { ... }`
    fn header(&mut self) -> Type {
        let mut of = Type::default();
        if self.class() == Some(Class::Declared) {
            of.name = Some(routine_name(self.bump()));
        }
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => {
                    self.items(Bracket::Params);
                }
                Some(Class::Keyword) if self.accept_word(b"if") => {
                    self.items(Bracket::Head);
                }
                Some(Class::Colon) => {
                    self.bump();
                    of.bases.extend(self.listed());
                }
                _ => break,
            }
        }
        of.body = self.block(Bracket::Block);
        of
    }

    /// What follows the name of a function.
    fn routine(&mut self) -> Routine {
        let mut found = Routine::default();
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => found.params = self.items(Bracket::Params),
                Some(Class::Attribute) => {
                    self.bump();
                }
                Some(Class::Keyword) if self.accept_word(b"if") => {
                    self.items(Bracket::Head);
                }
                Some(Class::Keyword) if matches!(self.text(), b"in" | b"out") => {
                    self.bump();
                    found.body.extend(self.items(Bracket::Head));
                    found.body.extend(self.block(Bracket::Contract));
                }
                _ => break,
            }
        }
        self.definition(&mut found, Bracket::Block);
        found
    }

    /// The statements of a function, or the one value it hands on.
    fn definition(&mut self, found: &mut Routine, bracket: Bracket) {
        let line = self.here();
        if self.accept(Class::Arrow) || self.accept(Class::Assign) {
            let value = self.expression(VALUE);
            found.body.push(self.expr(Node::Return(Some(Box::new(value))), line));
        } else if self.class() == Some(Class::Open(bracket)) {
            let items = self.block(bracket);
            found.body.push(self.expr(Node::Body(items), line));
        }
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
                    Expr::assign(op, left, right)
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
                    let right = self.expression(power(level) + u8::from(level != Level::Power));
                    Expr::infix(left, right)
                }
                Class::Postfix => {
                    let op = self.bump();
                    left.marked(op, line, self.line)
                }
                Class::Typed => {
                    let at = self.here();
                    Expr::typed(left, self.bump(), at)
                }
                Class::TypedRoutine => {
                    let returns = left.path();
                    let name = routine_name(self.bump());
                    let routine = Routine { name: Some(name), ..self.routine() };
                    typed_routine(self.expr(Node::Routine(Box::new(routine)), line), returns)
                }
                Class::Dot => {
                    self.bump();
                    let at = self.here();
                    match self.class() {
                        Some(Class::Name) => Expr::member(left, self.bump(), at),
                        _ => left,
                    }
                }
                Class::Bang => {
                    self.bump();
                    let args = match self.class() {
                        Some(Class::Open(Bracket::Template)) => self.items(Bracket::Template),
                        Some(Class::Name | Class::Constant | Class::Text) => vec![self.operand()],
                        _ => Vec::new(),
                    };
                    self.expr(Node::Instance(Box::new(left), args), line)
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Index) => {
                    let inner = self.items(Bracket::Index);
                    self.expr(Node::Index(Box::new(left), inner), line)
                }
                Class::FunctionType => {
                    self.bump();
                    self.items(Bracket::Params);
                    while self.accept(Class::Attribute) {}
                    Expr::nothing(line, self.line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Name) => name(self.bump()),
            Some(Class::Declared) => return Expr::declared(self.bump(), line),
            Some(Class::Text) => {
                while self.accept(Class::Text) {}
                Node::Constant
            }
            Some(Class::Prefix) => {
                let op = self.bump();
                return self.expression(PREFIX).marked(op, line, self.line);
            }
            Some(Class::New) => {
                self.bump();
                return Expr::made(self.expression(NEW), line);
            }
            Some(Class::NewClass) => {
                self.bump();
                let args = self.items(Bracket::Call);
                let bases = self.listed();
                let body = self.block(Bracket::Block);
                Expr::nested(args, bases, body, line, self.line)
            }
            Some(Class::Keyword) => {
                self.bump();
                let thrown = if self.starts() { vec![self.expression(VALUE)] } else { Vec::new() };
                Node::Merge(thrown)
            }
            Some(Class::Routine) => {
                let name = routine_name(self.bump());
                Node::Routine(Box::new(Routine { name: Some(name), ..self.routine() }))
            }
            Some(Class::Parameter) => {
                let name = Expr::declared(self.bump(), line);
                let mut found = Routine { params: vec![name], ..Routine::default() };
                self.definition(&mut found, Bracket::Body);
                Node::Routine(Box::new(found))
            }
            Some(Class::Open(Bracket::Lambda | Bracket::Body)) => {
                let mut found = Routine { params: self.items(Bracket::Lambda), ..Routine::default() };
                while self.accept(Class::Attribute) {}
                self.definition(&mut found, Bracket::Body);
                Node::Routine(Box::new(found))
            }
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            Some(Class::Open(bracket)) => Node::Merge(self.items(bracket)),
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }
}
