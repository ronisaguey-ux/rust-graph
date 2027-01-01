//! Groovy from tokens: statements, and one expression parser over the
//! precedence table of the language.
//!
//! `groovy_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `groovy_record.rs`;
//! `src/deep_facts/groovy.rs` builds the same tree off the CST.

use super::d_tree::{name, Expr, Node, Try, Type};
use super::fortran::MAX_DEPTH;
use super::groovy_record::Writer;
use super::groovy_tree::{
    annotation, bare, checked, closure, commanded, created, import, interpolated, item, kind, marked, method, reference, text_of, trailed,
};
use super::Parser;
use crate::lexer::groovy_scan::Level;
use crate::lexer::groovy_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const PAIR: u8 = 0;
const VALUE: u8 = 1;
const CHOICE: u8 = 2;
const PREFIX: u8 = 13;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Elvis => 3,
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
    /// `(token, start_line, end_line)` precomputed once to avoid rescanning
    /// token bytes for newlines on every `bump()`.
    toks: Vec<(Token, u32, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

#[inline]
fn count_newlines(bytes: &[u8]) -> u32 {
    let mut n = 0u32;
    for &b in bytes {
        if b == b'\n' {
            n += 1;
        }
    }
    n
}

impl Parser<'_> {
    pub(super) fn run_groovy(&mut self) {
        let raw = cut(self.src);
        let (mut toks, mut line) = (Vec::with_capacity(raw.len() / 2 + 1), 1u32);
        for token in raw {
            let nl = count_newlines(&self.src[token.start..token.end]);
            let end_line = line + nl;
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line, end_line));
            }
            line = end_line;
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
    #[inline]
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|(token, _, _)| token.class)
    }

    #[inline]
    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |(token, _, _)| &self.src[token.start..token.end])
    }

    #[inline]
    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line, _)| *line)
    }

    #[inline]
    fn bump(&mut self) -> &'a [u8] {
        if let Some(&(token, _, end_line)) = self.toks.get(self.at) {
            self.line = end_line;
            self.at += 1;
            &self.src[token.start..token.end]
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
            Some(Class::Keyword) => matches!(self.text(), b"new" | b"switch"),
            Some(Class::Open(bracket)) => {
                matches!(bracket, Bracket::Group | Bracket::List | Bracket::Params | Bracket::Closure | Bracket::Taking)
            }
            Some(Class::Name | Class::Key | Class::Constant | Class::Text | Class::Broken | Class::Quote | Class::Prefix) => true,
            Some(Class::Type | Class::Declared | Class::Routine | Class::Item | Class::Caller | Class::Parameter) => true,
            _ => false,
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                !matches!(self.text(), b"else" | b"catch" | b"finally" | b"case" | b"default" | b"extends" | b"implements" | b"permits")
            }
            Some(Class::Import | Class::Package | Class::Open(Bracket::Block)) => true,
            _ => self.starts(),
        }
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if let Some(label) = self.label().or_else(|| self.annotation()) {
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
            self.listed()
        } else if self.accept_word(b"default") {
            Vec::new()
        } else {
            return None;
        };
        self.accept(Class::Colon);
        Some(self.expr(Node::Case(values), line))
    }

    fn annotation(&mut self) -> Option<Expr> {
        let (line, text) = (self.here(), self.text());
        self.accept(Class::Annotation).then(|| {
            let args = (self.class() == Some(Class::Open(Bracket::Given))).then(|| self.items(Bracket::Given));
            annotation(text, args, line, self.line)
        })
    }

    /// What a clause holds: a block or one statement.
    fn body(&mut self) -> Expr {
        let line = self.line;
        while self.accept(Class::Modifier) || self.accept(Class::Label) || self.label().or_else(|| self.annotation()).is_some() {}
        if self.accept(Class::End) || !self.begins() {
            return Expr::nothing(line, self.line);
        }
        self.statement()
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
                let items = self.block(Bracket::Block).unwrap_or_default();
                self.expr(Node::Body(items), line)
            }
            Some(Class::Import) => {
                let node = import(self.bump());
                self.expr(node, line)
            }
            Some(Class::Package) => {
                self.bump();
                Expr::nothing(line, line)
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
    /// between each `;` or `:` apart.
    fn parts(&mut self, bracket: Bracket) -> Vec<Vec<Expr>> {
        let mut parts = vec![Vec::new()];
        if !self.accept(Class::Open(bracket)) {
            return parts;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if let Some(item) = self.annotation().or_else(|| self.starts().then(|| self.expression(ANY))) {
                parts.last_mut().expect("there is a first part").push(item);
            } else {
                if matches!(self.class(), Some(Class::End | Class::Colon)) {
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

    fn keyword(&mut self, line: u32) -> Node {
        match self.bump() {
            b"if" => {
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
                let colon = self.walks();
                let head = self.parts(Bracket::Head);
                if !colon {
                    return Expr::counted(head, self.body(), line);
                }
                let targets = head[0].len();
                Expr::walked(head.into_iter().flatten().collect(), targets, self.body(), line)
            }
            b"synchronized" => {
                let of = Expr::new(Node::Merge(vec![self.test()]), line, line);
                Node::Body(vec![of, self.body()])
            }
            b"try" => {
                let mut opened = self.items(Bracket::Head);
                let mut found = Try { body: self.body(), handlers: Vec::new(), last: None };
                while self.accept_word(b"catch") {
                    let mut names = Vec::new();
                    self.items(Bracket::Head).iter().for_each(|item| item.names(&mut names));
                    found.handlers.push((names.pop(), self.body()));
                }
                found.last = self.accept_word(b"finally").then(|| self.body());
                let node = Node::Try(Box::new(found));
                if opened.is_empty() {
                    return node;
                }
                opened.push(self.expr(node, line));
                Node::Body(opened)
            }
            b"return" => {
                let at = self.here();
                let items = self.listed();
                Node::Return((!items.is_empty()).then(|| Box::new(Expr::list(items, false, at, self.line))))
            }
            b"throw" | b"assert" => {
                let mut sides = Vec::new();
                while self.starts() {
                    sides.push(self.expression(ANY));
                    self.accept(Class::Colon);
                }
                checked(sides, line, self.line)
            }
            _ => Node::Type(Box::new(self.header())),
        }
    }

    /// True for `for (a in b)` and not for `for (a; b; c)`.
    fn walks(&self) -> bool {
        let (mut at, mut open) = (self.at + 1, 0);
        while let Some((token, _, _)) = self.toks.get(at) {
            match token.class {
                Class::Open(_) => open += 1,
                Class::Close(_) if open == 0 => return false,
                Class::Close(_) => open -= 1,
                Class::Colon if open == 0 => return true,
                Class::End if open == 0 => return false,
                _ => {}
            }
            at += 1;
        }
        false
    }

    /// `Name<T> extends Base { ... }`
    fn header(&mut self) -> Type {
        let mut of = Type::default();
        if self.class() == Some(Class::Declared) {
            of.name = Some(text_of(self.bump()));
        }
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => {
                    self.items(Bracket::Params);
                }
                Some(Class::Type) => {
                    let line = self.here();
                    of.bases.push(kind(self.bump(), line));
                }
                Some(Class::Modifier | Class::Comma) => {
                    self.bump();
                }
                Some(Class::Keyword) if matches!(self.text(), b"extends" | b"implements" | b"permits") => {
                    self.bump();
                }
                _ => break,
            }
        }
        of.body = self.block(Bracket::Members).unwrap_or_default();
        of
    }

    /// The name of a method and what follows it. `of` is what it results in.
    fn routine(&mut self, of: &[u8], line: u32) -> Expr {
        let name = Some(text_of(self.bump()));
        let params = self.items(Bracket::Params);
        while self.accept(Class::Modifier) {}
        let body_line = self.here();
        let body = self.block(Bracket::Block).map(|items| Expr::body(items, body_line, self.line));
        method(name, of, params, body, line, self.line)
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
                    let right = self.expression(power(level) + u8::from(!matches!(level, Level::Power | Level::Elvis)));
                    Expr::infix(left, right)
                }
                Class::Postfix => {
                    let op = self.bump();
                    marked(left, op, line, self.line)
                }
                Class::Dot => {
                    self.bump();
                    self.member(left)
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Closure | Bracket::Taking) => {
                    let closure = self.closure();
                    trailed(left, closure)
                }
                Class::Open(Bracket::Index) => {
                    let inner = self.items(Bracket::Index);
                    self.expr(Node::Index(Box::new(left), inner), line)
                }
                Class::Link => {
                    let at = self.here();
                    let left = Expr::member(left, self.bump(), at);
                    let left = self.given(left);
                    self.chained(left)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// What stands after a dot.
    fn member(&mut self, left: Expr) -> Expr {
        let at = self.here();
        match self.class() {
            Some(Class::Name) => Expr::member(left, bare(self.bump()), at),
            Some(Class::Caller) => {
                let left = Expr::member(left, self.bump(), at);
                self.command(left)
            }
            Some(Class::Quote) => {
                let name = self.operand();
                Expr::infix(left, name)
            }
            _ => left,
        }
    }

    /// `callee a, b c d`, from the first argument on.
    fn command(&mut self, callee: Expr) -> Expr {
        let args = self.listed();
        let left = commanded(callee, args, self.line);
        self.chained(left)
    }

    /// The arguments of a method in a command, in brackets or not.
    fn given(&mut self, callee: Expr) -> Expr {
        if self.class() != Some(Class::Open(Bracket::Call)) {
            if !self.starts() {
                return callee;
            }
            let args = self.listed();
            return commanded(callee, args, self.line);
        }
        let args = self.items(Bracket::Call);
        let left = Expr::call(callee, args, self.line);
        if !matches!(self.class(), Some(Class::Open(Bracket::Closure | Bracket::Taking))) {
            return left;
        }
        let closure = self.closure();
        trailed(left, closure)
    }

    /// `c d e f`: the methods called on what stands before them.
    fn chained(&mut self, mut left: Expr) -> Expr {
        while self.class() == Some(Class::Chain) {
            let at = self.here();
            left = Expr::member(left, self.bump(), at);
            left = self.given(left);
        }
        left
    }

    fn closure(&mut self) -> Expr {
        let line = self.here();
        let mut params = Vec::new();
        let taking = self.class() == Some(Class::Open(Bracket::Taking));
        self.bump();
        while taking && !matches!(self.class(), None | Some(Class::Close(_))) && !self.accept(Class::Arrow) {
            match self.annotation().or_else(|| self.starts().then(|| self.expression(ANY))) {
                Some(param) => params.push(param),
                None => self.at += 1,
            }
        }
        let body = self.lines();
        self.accept(Class::Close(if taking { Bracket::Taking } else { Bracket::Closure }));
        closure(params, body, line, self.line)
    }

    fn string(&mut self) -> Node {
        let mut parts = Vec::new();
        self.bump();
        while !self.accept(Class::Unquote) && self.class().is_some() {
            let line = self.here();
            match self.class() {
                Some(Class::Reference) => parts.push(reference(self.bump(), line)),
                Some(Class::Open(Bracket::Code)) => {
                    let items = self.block(Bracket::Code).unwrap_or_default();
                    parts.push(interpolated(items, line, self.line));
                }
                _ => self.at += 1,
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
            Some(Class::Name) => name(bare(self.bump())),
            Some(Class::Key | Class::Declared) => return Expr::declared(bare(self.bump()), line),
            Some(Class::Quote) => self.string(),
            Some(Class::Prefix) => {
                let op = self.bump();
                return marked(self.expression(PREFIX), op, line, self.line);
            }
            Some(Class::Type) => {
                let of = self.bump();
                match self.class() {
                    Some(Class::Declared) => {
                        let at = self.here();
                        return Expr::typed(kind(of, line), self.bump(), at);
                    }
                    Some(Class::Routine) => return self.routine(of, line),
                    _ => Node::Constant,
                }
            }
            Some(Class::Routine) => return self.routine(b"", line),
            Some(Class::Item) => {
                self.bump();
                let args = self.items(Bracket::Call);
                let body = self.block(Bracket::Nested);
                return item(args, body, line, self.line);
            }
            Some(Class::Caller) => {
                let callee = Expr::new(name(self.bump()), line, line);
                return self.command(callee);
            }
            Some(Class::Parameter) => {
                let param = Expr::declared(self.bump(), line);
                return self.lambda(vec![param], line);
            }
            Some(Class::Open(Bracket::Params)) => {
                let params = self.items(Bracket::Params);
                return self.lambda(params, line);
            }
            Some(Class::Open(Bracket::Closure | Bracket::Taking)) => return self.closure(),
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            Some(Class::Open(bracket)) => Node::Merge(self.items(bracket)),
            Some(Class::Keyword) if self.bump() == b"switch" => {
                let of = self.test();
                let at = self.here();
                let body = self.block(Bracket::Block).unwrap_or_default();
                Expr::switched(of, Expr::body(body, at, self.line), line, self.line)
            }
            Some(Class::Keyword) => return self.creation(line),
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }

    /// What `new` makes.
    fn creation(&mut self, line: u32) -> Expr {
        let of = if self.class() == Some(Class::Type) { self.bump() } else { b"" };
        if self.class() == Some(Class::Open(Bracket::List)) {
            let items = self.items(Bracket::List);
            return self.expr(Node::Merge(items), line);
        }
        let args = (self.class() == Some(Class::Open(Bracket::Call))).then(|| self.items(Bracket::Call));
        let body = self.block(Bracket::Nested);
        created(of, args, body, line, self.line)
    }

    /// `-> a`, `-> { ... }`
    fn lambda(&mut self, params: Vec<Expr>, line: u32) -> Expr {
        self.accept(Class::Arrow);
        let body = if self.starts() { vec![self.expression(VALUE)] } else { Vec::new() };
        closure(params, body, line, self.line)
    }
}
