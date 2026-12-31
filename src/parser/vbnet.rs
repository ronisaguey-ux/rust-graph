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
        let (mut cutter, mut toks) = (Cutter::default(), Vec::with_capacity(src.len() / 6));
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
        if let Some(token) = self.toks.get(self.at) {
            let text = &self.src[token.start..token.end];
            self.line = match token.class {
                Class::Newline | Class::Text | Class::Broken => token.line + breaks(text),
                _ => token.line,
            };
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
                Some(Class::Keyword) if bracket == Bracket::Params && self.is_word(b"as") => drop(self.declared_type()),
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
                    _ => {
                        let _ = self.declared_type();
                        self.listed()
                    }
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

    /// The statement that a word starts.
    fn keyword(&mut self, line: u32) -> Option<Expr> {
        let raw = self.bump();
        let mut buf = [0u8; 16];
        let word: &[u8] = if raw.len() <= buf.len() {
            for (dst, &src) in buf.iter_mut().zip(raw) {
                *dst = src.to_ascii_lowercase();
            }
            &buf[..raw.len()]
        } else {
            raw
        };
        let found = match word {
            b"as" => {
                while self.class() == Some(Class::Open(Bracket::Attribute)) {
                    self.items(Bracket::Attribute);
                }
                if self.starts() {
                    self.expression(TYPE);
                }
                let items = self.listed();
                Expr::declared(&[], items, line, self.line)
            }
            b"if" => {
                let test = self.given();
                self.accept_word(b"then");
                let items = match self.block() {
                    Some(items) => items,
                    None => self.inline(),
                };
                Expr::conditional(test, items, line, self.line)
            }
            b"else" => self.expr(Node::Clause(Clause::Else, None), line),
            b"finally" => self.expr(Node::Clause(Clause::Finally, None), line),
            b"case" if self.accept_word(b"else") => self.expr(Node::Clause(Clause::Else, None), line),
            b"case" => {
                let tests = self.listed();
                let tests = self.expr(Node::Merge(tests), line);
                self.expr(Node::Clause(Clause::Arm, Some(Box::new(tests))), line)
            }
            b"catch" => {
                let error = self.value();
                let test = self.accept_word(b"when").then(|| self.given());
                Expr::caught(error, test, line, self.line)
            }
            b"for" => {
                self.accept_word(b"each");
                let mut head = self.given();
                if self.accept_word(b"in") {
                    let list = self.given();
                    head = Expr::assign(head, list, false);
                }
                let body = self.body(line);
                // `Next a`
                self.value();
                Expr::walked(head, body, line, self.line)
            }
            b"do" => {
                let before = self.until();
                let body = Box::new(self.body(line));
                let node = match (before, self.until()) {
                    (None, Some(after)) => Node::Repeat(body, Box::new(after)),
                    (before, _) => Node::While(Box::new(before.unwrap_or_else(|| Expr::nothing(line, line))), body),
                };
                self.expr(node, line)
            }
            b"while" => {
                let test = Box::new(self.given());
                let body = Box::new(self.body(line));
                self.expr(Node::While(test, body), line)
            }
            b"try" => {
                let items = self.block().unwrap_or_default();
                Expr::attempt(items, line, self.line)
            }
            b"with" => {
                let subject = Box::new(self.given());
                let body = Box::new(self.body(line));
                self.expr(Node::With(subject, body), line)
            }
            b"using" => {
                let items = self.listed();
                let head = self.expr(Node::Declare(items), line);
                let body = self.body(line);
                Expr::headed(head, body.node, line, self.line)
            }
            b"synclock" => {
                let head = self.given();
                let head = self.expr(Node::Merge(vec![head]), line);
                let body = self.body(line);
                Expr::headed(head, body.node, line, self.line)
            }
            b"return" | b"yield" => {
                let value = self.value().map(Box::new);
                self.expr(Node::Return(value), line)
            }
            b"throw" | b"error" | b"removehandler" | b"erase" => {
                let items = self.listed();
                self.expr(Node::Merge(items), line)
            }
            b"raiseevent" => self.given(),
            b"addhandler" => {
                let items = self.listed();
                Expr::handled(items, line, self.line)
            }
            b"redim" => {
                let preserve = self.accept_word(b"preserve");
                let items = self.listed();
                Expr::resized(items, preserve, line, self.line)
            }
            b"imports" => {
                let items = self.listed();
                self.expr(Expr::imported(&items), line)
            }
            b"inherits" | b"implements" => {
                let bases = self.listed();
                let bases = self.expr(Node::List(bases), line);
                self.expr(Node::Clause(Clause::Bases, Some(Box::new(bases))), line)
            }
            _ if raw.get(..6).is_some_and(|head| head.eq_ignore_ascii_case(b"select")) => {
                let of = self.given();
                let items = self.block().unwrap_or_default();
                Expr::choice(of, items, line, self.line)
            }
            _ => return None,
        };
        Some(found)
    }

    /// `While a`, `Until a`
    fn until(&mut self) -> Option<Expr> {
        let found = self.is_word(b"while") || self.is_word(b"until");
        found.then(|| {
            self.bump();
            self.given()
        })
    }

    /// The statements that stand on the line of their `If`, up to its end.
    fn inline(&mut self) -> Vec<Expr> {
        let (mut items, mut other) = (Vec::new(), false);
        loop {
            match self.class() {
                None | Some(Class::Newline | Class::Close(_)) => return items,
                // The `Else` of another `If` around it.
                Some(Class::Keyword) if self.is_word(b"else") && std::mem::replace(&mut other, true) => return items,
                _ => items.extend(self.statement()),
            }
        }
    }

    /// `Sub a(b As c) Handles d`, `Property a As b`, `Get`
    fn routine(&mut self) -> Expr {
        let line = self.here();
        let word = self.bump();
        let mut found = Routine { name: Some(name(word)), ..Routine::default() };
        if self.class() == Some(Class::Name) {
            let mut n = name(self.bump());
            while self.accept(Class::Dot) {
                if self.class() == Some(Class::Name) {
                    n.push('.');
                    n.push_str(&name(self.bump()));
                }
            }
            found.name = Some(n);
        }
        let mut value = None;
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Types)) => drop(self.items(Bracket::Types)),
                Some(Class::Open(Bracket::Params)) => found.params = self.items(Bracket::Params),
                Some(Class::Assign) => {
                    self.bump();
                    value = self.value();
                }
                Some(Class::Keyword) if self.is_word(b"as") => found.result = self.declared_type(),
                Some(Class::Keyword) if self.is_word(b"lib") || self.is_word(b"alias") => {
                    self.bump();
                    self.value();
                }
                Some(Class::Keyword) if self.is_word(b"handles") => {
                    self.bump();
                    found.handles.extend(self.listed());
                }
                Some(Class::Keyword) if self.is_word(b"implements") => {
                    self.bump();
                    self.listed();
                }
                _ => break,
            }
        }
        if let Some(items) = self.block() {
            found.body = Some(Expr::body(items, line, self.line));
        }
        Expr::routine(word, found, value, line, self.line)
    }

    /// `Class a(Of b)`, `Enum a As b`, `Namespace a.b`
    fn class_type(&mut self) -> Expr {
        let line = self.here();
        let word = self.bump();
        let mut named = String::new();
        let mut after_dot = false;
        loop {
            match self.class() {
                Some(Class::Name) => {
                    let part = name(self.bump());
                    if named.is_empty() || after_dot {
                        named = part;
                    }
                    after_dot = false;
                }
                Some(Class::Dot) => {
                    self.bump();
                    after_dot = true;
                }
                Some(Class::Open(Bracket::Types)) => {
                    drop(self.items(Bracket::Types));
                    after_dot = false;
                }
                Some(Class::Open(Bracket::Params)) => {
                    drop(self.items(Bracket::Params));
                    after_dot = false;
                }
                Some(Class::Keyword) if self.is_word(b"as") => {
                    drop(self.declared_type());
                    after_dot = false;
                }
                Some(Class::Assign | Class::Constant) => {
                    self.bump();
                    after_dot = false;
                }
                _ => break,
            }
        }
        let items = self.block().unwrap_or_default();
        Expr::class(word, named, items, line, self.line)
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
                Class::Assign | Class::Update if ASSIGN >= least => {
                    self.bump();
                    let right = self.expression(ASSIGN);
                    Expr::assign(left, right, class == Class::Update)
                }
                Class::Named if NAMED >= least => {
                    self.bump();
                    let right = self.expression(NAMED);
                    self.expr(Node::Named(Box::new(left), Box::new(right)), line)
                }
                Class::Keyword if TYPED >= least && self.is_word(b"as") => match self.declared_type() {
                    Some(of) => Expr::typed(left, of),
                    None => left,
                },
                Class::Infix(level) if power(level) >= least => {
                    self.bump();
                    let right = self.expression(power(level) + 1);
                    Expr::infix(left, right)
                }
                Class::TypeTest if COMPARE >= least => {
                    self.bump();
                    self.expression(COMPARE + 1);
                    left
                }
                Class::Nullable => {
                    self.bump();
                    left
                }
                Class::Dot => {
                    self.bump();
                    let at = self.here();
                    match self.class() {
                        Some(Class::Name) => Expr::member(left, name(self.bump()), at),
                        _ => left,
                    }
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    Expr::call(left, args, self.line)
                }
                Class::Open(Bracket::Types) => {
                    self.items(Bracket::Types);
                    left
                }
                Class::Open(bracket @ (Bracket::Bounds | Bracket::Index)) => {
                    let bounds = self.items(bracket);
                    self.expr(Node::Array(Box::new(left), bounds), line)
                }
                Class::Argument => {
                    let mut args = Vec::new();
                    while matches!(self.class(), Some(Class::Argument | Class::ArgumentComma)) {
                        self.bump();
                        args.extend(self.value());
                    }
                    Expr::call(left, args, self.line)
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
            Some(Class::Name) => Node::Name(name(self.bump())),
            Some(Class::Text) => holes(self.bump(), line, self.depth),
            Some(class @ (Class::Prefix | Class::Not)) => {
                self.bump();
                let inner = self.expression(if class == Class::Not { NOT } else { PREFIX });
                return Expr::prefixed(inner, line);
            }
            // `.a` in a `With`: the dot is left to follow what it is about.
            Some(Class::Dot) => Node::Subject,
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::group(items, line, self.line);
            }
            Some(Class::Open(bracket)) => Node::List(self.items(bracket)),
            Some(Class::Lambda) => self.lambda(line),
            Some(Class::Query) => {
                let mut items = Vec::new();
                loop {
                    match self.class() {
                        // `From a In b`, `Join a In b`
                        Some(Class::Query) if self.text().eq_ignore_ascii_case(b"in") => {
                            self.bump();
                            let list = self.given();
                            let target = items.pop();
                            items.push(Expr::drawn(target, list));
                        }
                        Some(Class::Query | Class::Comma) => drop(self.bump()),
                        _ if self.starts() => items.push(self.expression(ANY)),
                        _ => break Node::Query(items),
                    }
                }
            }
            Some(Class::Keyword) => return self.creation(line),
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }

    /// `Sub(a) b`, `Function(a) ... End Function`
    fn lambda(&mut self, line: u32) -> Node {
        self.bump();
        let mut found = Routine::default();
        if self.class() == Some(Class::Open(Bracket::Params)) {
            found.params = self.items(Bracket::Params);
        }
        found.result = self.declared_type();
        found.body = match self.block() {
            Some(items) => Some(Expr::body(items, line, self.line)),
            None if self.accept_word(b"if") => {
                let test = self.given();
                self.accept_word(b"then");
                let first = self.given();
                let other = self.accept_word(b"else").then(|| (None, self.given()));
                let arms = [(Some(test), first)].into_iter().chain(other).collect();
                Some(self.expr(Node::Branch(arms), line))
            }
            None => {
                while [&b"throw"[..], b"raiseevent", b"return"].iter().any(|word| self.is_word(word)) {
                    self.bump();
                }
                self.value()
            }
        };
        Node::Routine(Box::new(found))
    }

    /// `New a.b(Of c)(d) With {.e = f}`, `New a(4) {}`
    fn creation(&mut self, line: u32) -> Expr {
        self.bump();
        let mut class = None;
        if self.class() == Some(Class::Name) {
            let mut found = Expr::new(Node::Name(name(self.bump())), line, self.line);
            loop {
                match self.class() {
                    Some(Class::Dot) => {
                        self.bump();
                        if self.class() == Some(Class::Name) {
                            let at = self.here();
                            found = Expr::member(found, name(self.bump()), at);
                        }
                    }
                    Some(Class::Open(Bracket::Types)) => drop(self.items(Bracket::Types)),
                    _ => break,
                }
            }
            class = Some(found);
        }
        let (mut args, mut array) = (Vec::new(), false);
        if self.class() == Some(Class::Open(Bracket::Call)) {
            args = self.items(Bracket::Call);
        }
        while self.class() == Some(Class::Open(Bracket::Bounds)) {
            args.append(&mut self.items(Bracket::Bounds));
            array = true;
        }
        let filled = self.accept_word(b"with") || self.accept_word(b"from");
        let values = match self.class() {
            Some(Class::Open(bracket @ (Bracket::Members | Bracket::Array))) if filled || array => self.items(bracket),
            _ => Vec::new(),
        };
        Expr::made_by(class, args, array, values, line, self.line)
    }
}
