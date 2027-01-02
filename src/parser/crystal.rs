//! Crystal and Ruby from tokens: one expression parser over the precedence
//! table that both languages have.
//!
//! `crystal_tokens` and `ruby_tokens` have decided what every token is where it
//! stands, so nothing here looks at a blank. What the tree means is in `crystal_record.rs`;
//! `src/deep_facts/crystal.rs` builds the same tree off the CST.

use super::crystal_record::Writer;
use super::crystal_tree::{field, hole, label, omitted, symbol, type_name, unquoted, Control, Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::crystal_scan::Level;
use crate::lexer::crystal_tokens::{Bracket, Class, Cutter};
use crate::lexer::ruby_tokens;

/// How tightly what is no infix operator holds, among the levels of `power`.
const MODIFIER: u8 = 0;
const ASSIGN: u8 = 2;
const SEQUENCE: u8 = 3;
const DO: u8 = 4;
const ARGUMENT: u8 = 5;
const TYPED: u8 = 7;
const VALUE: u8 = 8;
const TERNARY: u8 = 9;
const PREFIX: u8 = 20;

/// How tightly an operator holds its sides, and whether it groups to the right.
fn power(level: Level) -> (u8, bool) {
    match level {
        Level::Words => (1, false),
        Level::Assign => (ASSIGN, true),
        Level::Pair => (6, true),
        Level::Arrow => (VALUE, true),
        Level::Range => (10, false),
        Level::Or => (11, false),
        Level::And => (12, false),
        Level::Equal => (13, false),
        Level::Compare => (14, false),
        Level::Either => (15, false),
        Level::Both => (16, false),
        Level::Shift => (17, false),
        Level::Plus => (18, false),
        Level::Times => (19, false),
        Level::Power => (21, true),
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
    ruby: bool,
}

impl Parser<'_> {
    pub(super) fn run_crystal(&mut self) {
        thread_local! {
            static CRYSTAL_CUTTER: std::cell::RefCell<Cutter> =
                std::cell::RefCell::new(Cutter::default());
        }
        let program = CRYSTAL_CUTTER.with(|cell| {
            let mut cutter = cell.borrow_mut();
            cutter.reset();
            self.crystal_program(false, |src, start| cutter.next(src, start))
        });
        Writer::crystal(self, &program);
    }

    pub(super) fn run_ruby(&mut self) {
        thread_local! {
            static RUBY_CUTTER: std::cell::RefCell<ruby_tokens::Cutter> =
                std::cell::RefCell::new(ruby_tokens::Cutter::default());
        }
        let program = RUBY_CUTTER.with(|cell| {
            let mut cutter = cell.borrow_mut();
            cutter.reset();
            self.crystal_program(true, |src, start| cutter.next(src, start))
        });
        Writer::ruby(self, &program);
    }

    fn crystal_program(&mut self, ruby: bool, mut cut: impl FnMut(&[u8], usize) -> (Class, usize)) -> Expr {
        thread_local! {
            static TOKS: std::cell::RefCell<Vec<Token>> = std::cell::RefCell::new(Vec::new());
        }
        TOKS.with(|cell| {
            let mut toks = cell.borrow_mut();
            toks.clear();
            let (mut start, mut line) = (0usize, 1u32);
            while start < self.src.len() {
                let (class, end) = cut(self.src, start);
                let token_line = line;
                match class {
                    Class::Newline | Class::HeredocOpen | Class::LeadOpen
                        if end == start + 1 && self.src[start] == b'\n' =>
                    {
                        line += 1;
                    }
                    Class::Blank | Class::Argument if end == start + 1 => {
                        if self.src[start] == b'\n' {
                            line += 1;
                        }
                    }
                    Class::Blank
                    | Class::Argument
                    | Class::Comment
                    | Class::Newline
                    | Class::Text
                    | Class::Regex
                    | Class::Broken
                    | Class::StringOpen
                    | Class::StringText
                    | Class::StringClose
                    | Class::HeredocOpen
                    | Class::LeadOpen
                    | Class::Label
                    | Class::Symbol => {
                        for &byte in &self.src[start..end] {
                            if byte == b'\n' {
                                line += 1;
                            }
                        }
                    }
                    _ => {}
                }
                if !matches!(class, Class::Blank | Class::Comment) {
                    toks.push(Token {
                        class,
                        start: start as u32,
                        end: end as u32,
                        line: token_line,
                        end_line: line,
                    });
                }
                start = end;
            }
            let mut reader = Reader { src: self.src, toks: &toks, at: 0, depth: 0, line: 1, ruby };
            let mut items = Vec::new();
            while reader.at < reader.toks.len() {
                items.append(&mut reader.list());
                reader.at += 1;
            }
            if toks.capacity() > 65_536 {
                toks.clear();
                toks.shrink_to_fit();
            }
            self.facts.symbols[0].end_line = line;
            self.facts.lines = line;
            Expr::new(Node::Body(items), 1, line)
        })
    }
}

impl<'a> Reader<'a> {
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|token| token.class)
    }

    fn text(&self) -> &'a [u8] {
        self.toks
            .get(self.at)
            .map_or(b"", |token| &self.src[token.start as usize..token.end as usize])
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |token| token.line)
    }

    fn is_keyword(&self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text() == word
    }

    fn bump(&mut self) -> &'a [u8] {
        if let Some(token) = self.toks.get(self.at) {
            let text = &self.src[token.start as usize..token.end as usize];
            self.line = token.end_line;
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
            Some(Class::Omitted | Class::Not | Class::HeredocOpen | Class::LeadOpen) => true,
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
                Some(Class::Open(Bracket::Tag)) => items.push(self.nested(|reader| reader.tag(Bracket::Tag))),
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

    /// `{% if a %}`: what it does, and the code in it.
    fn tag(&mut self, bracket: Bracket) -> Expr {
        let line = self.here();
        self.bump();
        let word = if self.class() == Some(Class::Control) { self.bump() } else { b"" };
        let mut items = self.list();
        // `for a, b in c` names what it runs over last.
        while self.class() == Some(Class::Keyword) {
            self.bump();
            items = self.list();
        }
        self.accept(Class::Close(bracket));
        self.expr(Node::Tag(Control::of(word), items), line)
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
                    let test = if self.ruby { self.condition() } else { self.value() };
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
                Class::Keyword if DO >= least && self.text() == b"do" => {
                    self.bump();
                    let params = self.params();
                    let body = self.attempt(line);
                    self.accept_word(b"end");
                    Expr::block(left, params, body, self.line)
                }
                Class::Named if ARGUMENT >= least => {
                    self.bump();
                    let value = self.expression(ARGUMENT);
                    Expr::named(left, value)
                }
                Class::Typed if TYPED >= least => {
                    self.bump();
                    let typed = self.expression(TYPED + 1);
                    let decl = self.expr(Node::Typed(Box::new(left), type_name(&typed)), line);
                    // getter value : Int32 { ... }: the brace block is the macro's block.
                    match typed.node {
                        Node::Block(_, params, body) => Expr::block(decl, params, *body, self.line),
                        _ => decl,
                    }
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
                    // `a.(b)` is `a.call(b)`.
                    if self.ruby && self.class() == Some(Class::Open(Bracket::Group)) {
                        let name = self.expr(Node::Name("call".to_string()), self.here());
                        let args = self.items(Bracket::Group);
                        left = Expr::call(Expr::member(left, name, false), args, self.line);
                        continue;
                    }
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
                Class::StringOpen | Class::HeredocOpen => {
                    let mut items = self.string();
                    items.insert(0, left);
                    self.expr(Node::Merge(items), line)
                }
                Class::Open(Bracket::Glued) => {
                    let items = self.items(Bracket::Glued);
                    Expr::glued(left, &hole(&items), items, self.line)
                }
                // A tag in the middle of a value only chooses parts of it.
                Class::Open(Bracket::Inner) => {
                    self.tag(Bracket::Inner);
                    left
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

    /// `a and b` after an `if` that ends a statement.
    fn condition(&mut self) -> Expr {
        let mut left = self.nested(Self::side);
        while self.class() == Some(Class::Infix(Level::Words)) {
            let op = self.bump();
            let right = self.nested(Self::side);
            left = Expr::infix(op, left, right);
        }
        left
    }

    fn side(&mut self) -> Expr {
        let left = self.expression(DO);
        if self.class() != Some(Class::Infix(Level::Assign)) {
            return left;
        }
        let op = self.bump();
        let right = self.nested(Self::side);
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
                let mut items = self.items(bracket);
                items.retain(|item| !matches!(item.node, Node::Constant));
                let node = if items.is_empty() { Node::Constant } else { Node::Merge(items) };
                return self.expr(node, line);
            }
            Class::Open(Bracket::Choice) => return self.choice(line),
            Class::Open(Bracket::Inner) => {
                self.tag(Bracket::Inner);
                return self.nested(Self::operand);
            }
            Class::Open(_) => {
                let items = self.items(Bracket::Macro);
                let name = self.expr(Node::Written(hole(&items), items), line);
                return self.written(name);
            }
            Class::StringOpen | Class::HeredocOpen => {
                let items = self.string();
                return self.expr(Node::Merge(items), line);
            }
            // The body of a heredoc before the value it is not part of.
            Class::LeadOpen => {
                let mut items = self.string();
                items.push(self.nested(Self::operand));
                return self.expr(Node::Merge(items), line);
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
            Class::Prefix => Expr::prefixed(text, self.expression(PREFIX)),
            Class::Symbol => symbol(text),
            Class::Omitted => omitted(text, line),
            Class::Not => Node::Merge(vec![self.nested(Self::value)]),
            Class::Label => Node::Label(label(text), Box::new(self.expression(ARGUMENT))),
            Class::Implicit => {
                let field = self.nested(Self::field);
                return Expr::member(Expr::nothing(line, line), field, false);
            }
            Class::Global => return self.nested(Self::field),
            Class::Proc => {
                let params = match self.class() {
                    Some(Class::Open(Bracket::Group)) => self.items(Bracket::Group),
                    _ if self.ruby && self.starts() => self.arguments(),
                    _ => Vec::new(),
                };
                if self.accept(Class::Typed) {
                    self.expression(VALUE);
                }
                let body = if self.accept_word(b"do") {
                    let body = self.attempt(line);
                    self.accept_word(b"end");
                    body
                } else {
                    let items = self.items(Bracket::Body);
                    self.expr(Node::Body(items), line)
                };
                Node::Proc(params, Box::new(body))
            }
            Class::Declare => {
                let signature = self.expression(if text == b"def" { ARGUMENT } else { MODIFIER });
                self.bounds();
                // `def size = @size`
                let body = if self.accept(Class::Infix(Level::Assign)) { self.nested(Self::value) } else { Expr::nothing(line, line) };
                Node::Method(Box::new(signature), Box::new(body))
            }
            Class::Keyword => return self.keyword(text, line),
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

    /// `{% if a %} 1 {% else %} 2 {% end %}`
    fn choice(&mut self, line: u32) -> Expr {
        let mut items = vec![self.tag(Bracket::Choice)];
        items.append(&mut self.list());
        if self.class() == Some(Class::Open(Bracket::Chosen)) {
            self.tag(Bracket::Chosen);
        }
        self.expr(Node::Choice(items), line)
    }

    /// The code in a string.
    fn string(&mut self) -> Vec<Expr> {
        self.bump();
        let mut parts = Vec::new();
        while let Some(class) = self.class() {
            let line = self.here();
            match class {
                Class::Open(Bracket::Field) => parts.append(&mut self.items(Bracket::Field)),
                Class::Open(Bracket::Macro) => {
                    let items = self.items(Bracket::Macro);
                    parts.push(self.expr(Node::Written(hole(&items), items), line));
                }
                Class::StringText => {
                    self.bump();
                }
                Class::StringClose => {
                    self.bump();
                    break;
                }
                _ => break,
            }
        }
        parts
    }

    /// `forall T, U`
    fn bounds(&mut self) {
        if self.accept_word(b"forall") {
            self.expression(ARGUMENT);
            while matches!(self.class(), Some(Class::Comma | Class::BareComma)) {
                self.bump();
                self.expression(ARGUMENT);
            }
        }
    }

    fn keyword(&mut self, word: &[u8], line: u32) -> Expr {
        let node = match word {
            b"require" => match self.expression(MODIFIER).node {
                Node::Text(module) => Node::Require(module),
                _ => Node::Constant,
            },
            b"module" | b"class" | b"struct" | b"union" | b"enum" | b"lib" | b"annotation" => {
                let of = self.expression(MODIFIER);
                let body = self.attempt(line);
                self.accept_word(b"end");
                Expr::opened(of, body)
            }
            b"alias" if self.ruby => {
                let name = self.nested(Self::operand);
                Expr::alias(name, self.nested(Self::operand))
            }
            b"undef" => {
                self.expression(SEQUENCE);
                Node::Constant
            }
            b"for" => {
                let target = self.expression(SEQUENCE);
                self.accept_word(b"in");
                let list = self.expression(MODIFIER);
                let body = self.body(line);
                self.accept_word(b"end");
                Expr::walked(target, list, body)
            }
            b"alias" | b"type" | b"private" | b"protected" | b"abstract" => return self.expression(MODIFIER),
            b"def" | b"macro" | b"fun" => {
                let signature = Box::new(self.expression(ARGUMENT));
                self.bounds();
                let body = Box::new(self.attempt(line));
                self.accept_word(b"end");
                if word == b"macro" { Node::Macro(signature, body) } else { Node::Method(signature, body) }
            }
            b"if" | b"unless" => self.branch(line),
            b"while" | b"until" => {
                let test = self.expression(MODIFIER);
                let body = self.body(line);
                self.accept_word(b"end");
                Node::While(Box::new(test), Box::new(body))
            }
            b"case" | b"select" => {
                let mut items = Vec::new();
                if word == b"case" && self.starts() {
                    items.push(self.expression(MODIFIER));
                }
                items.append(&mut self.list());
                let node = self.cases();
                items.push(self.expr(node, line));
                self.accept_word(b"end");
                Node::Body(items)
            }
            b"begin" => {
                let body = self.attempt(line);
                self.accept_word(b"end");
                return body;
            }
            b"return" => Node::Return(self.starts().then(|| Box::new(self.expression(SEQUENCE)))),
            b"break" | b"next" if self.starts() => Node::Merge(vec![self.expression(SEQUENCE)]),
            b"with" => {
                let mut items = vec![self.expression(ARGUMENT)];
                self.accept_word(b"yield");
                if self.starts() {
                    items.push(self.expression(SEQUENCE));
                }
                Node::Merge(items)
            }
            _ => Node::Constant,
        };
        self.expr(node, line)
    }

    fn branch(&mut self, line: u32) -> Node {
        let test = self.expression(MODIFIER);
        let mut arms = vec![(Some(test), self.body(line))];
        loop {
            let line = self.here();
            if self.accept_word(b"elsif") {
                let test = self.expression(MODIFIER);
                arms.push((Some(test), self.body(line)));
            } else if self.accept_word(b"else") {
                arms.push((None, self.body(line)));
            } else {
                self.accept_word(b"end");
                return Node::Branch(arms);
            }
        }
    }

    fn cases(&mut self) -> Node {
        let mut arms = Vec::new();
        loop {
            let line = self.here();
            let matches = self.ruby && self.is_keyword(b"in");
            if self.accept_word(b"when") || self.accept_word(b"in") {
                let test = self.expression(MODIFIER);
                let test = if matches { test.pattern() } else { test };
                arms.push((Some(test), self.body(line)));
            } else if self.accept_word(b"else") {
                arms.push((None, self.body(line)));
            } else {
                return Node::Branch(arms);
            }
        }
    }

    /// Statements, and what happens when one of them raises.
    fn attempt(&mut self, line: u32) -> Expr {
        let body = self.body(line);
        let mut found = Try { body, handlers: Vec::new(), other: None, last: None };
        loop {
            let at = self.here();
            if self.accept_word(b"rescue") {
                let of = self.starts().then(|| self.expression(MODIFIER));
                found.handlers.push((of.and_then(|of| of.rescued()), self.body(at)));
            } else if self.accept_word(b"else") {
                found.other = Some(self.body(at));
            } else if self.accept_word(b"ensure") {
                found.last = Some(self.body(at));
            } else if found.handlers.is_empty() && found.other.is_none() && found.last.is_none() {
                return found.body;
            } else {
                return self.expr(Node::Try(Box::new(found)), line);
            }
        }
    }
}
