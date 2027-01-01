//! Dart from tokens: statements, and one expression parser over the precedence
//! table of the language.
//!
//! `dart_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `dart_record.rs`;
//! `src/deep_facts/dart.rs` builds the same tree off the CST.

use super::d_tree::{name, Expr, Node, Try};
use super::dart_record::Writer;
use super::dart_tree::{
    alias, annotation, assign, call, cascade, closure, collected, declared, directive, handler, header, interpolated, item, kind, label, looped,
    matched, member, reference, routine, switched, thrown, typed, Code, Step,
};
use super::fortran::MAX_DEPTH;
use super::Parser;
use crate::lexer::dart_scan::Level;
use crate::lexer::dart_tokens::{cut, Bracket, Class, Token};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const PAIR: u8 = 1;
const VALUE: u8 = 2;
const CASCADE: u8 = 3;
const CHOICE: u8 = 4;
const PREFIX: u8 = 16;

/// How tightly an operator holds its sides.
fn power(level: Level) -> u8 {
    match level {
        Level::Match => 0,
        Level::Null => 5,
        Level::Either => 6,
        Level::Both => 7,
        Level::Equal => 8,
        Level::Compare => 9,
        Level::Or => 10,
        Level::Xor => 11,
        Level::And => 12,
        Level::Shift => 13,
        Level::Plus => 14,
        Level::Times => 15,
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
    pub(super) fn run_dart(&mut self) {
        let raw = cut(self.src);
        let mut toks = Vec::with_capacity(raw.len() / 2);
        let mut line = 1u32;
        for token in raw {
            let newlines = self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
            let end_line = line + newlines;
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

    fn opens(&self, bracket: Bracket) -> bool {
        self.class() == Some(Class::Open(bracket))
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
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::List | Bracket::Table | Bracket::Params),
            Some(Class::Name | Class::Key | Class::Constant | Class::Text | Class::Broken | Class::Quote | Class::Prefix) => true,
            Some(Class::Type | Class::Declared | Class::Select) => true,
            _ => false,
        }
    }

    /// True when a statement may start with the next token.
    fn begins(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => {
                let clause = matches!(
                    self.text(),
                    b"else" | b"catch" | b"finally" | b"case" | b"default" | b"extends" | b"implements" | b"with" | b"on" | b"="
                );
                !clause && !self.catches()
            }
            Some(Class::Directive | Class::Routine | Class::Item | Class::Open(Bracket::Block)) => true,
            Some(Class::Modifier) if self.text().starts_with(b"typedef") => true,
            _ => self.starts(),
        }
    }

    /// True for `on A`.
    fn catches(&self) -> bool {
        self.text().strip_prefix(b"on").is_some_and(|rest| rest.first().is_some_and(|byte| !byte.is_ascii_alphanumeric()))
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

    /// The block of a `try` and its like.
    fn braced(&mut self) -> Expr {
        let line = self.here();
        let items = self.block(Bracket::Block).unwrap_or_default();
        Expr::body(items, line, self.line)
    }

    fn label(&mut self) -> Option<Expr> {
        let line = self.here();
        let value = if self.accept_word(b"case") {
            self.starts().then(|| self.expression(ANY))
        } else if self.accept_word(b"default") {
            None
        } else {
            return None;
        };
        self.accept(Class::Colon);
        Some(label(value, line, self.line))
    }

    fn annotation(&mut self) -> Option<Expr> {
        let (line, text) = (self.here(), self.text());
        self.accept(Class::Annotation).then(|| {
            let args = self.opens(Bracket::Given).then(|| self.items(Bracket::Given));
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
        let class = |at: usize| self.toks.get(at).map(|(token, _, _)| token.class);
        let runs = match class(self.at) {
            Some(Class::Routine) => true,
            Some(Class::Type) => {
                let next = self.at + 1;
                class(next + usize::from(class(next) == Some(Class::Modifier))) == Some(Class::Routine)
            }
            _ => false,
        };
        let found = match self.class() {
            _ if runs => self.routine(line),
            Some(Class::Open(Bracket::Block)) => self.braced(),
            Some(Class::Directive) => {
                let node = directive(self.bump());
                self.expr(node, line)
            }
            Some(Class::Modifier) if self.text().starts_with(b"typedef") => {
                let bytes = self.bump();
                alias(bytes, line).map_or_else(|| Expr::nothing(line, self.line), |node| self.expr(node, line))
            }
            Some(Class::Item) => self.item(line),
            Some(Class::Keyword) if !self.starts() => self.keyword(line),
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

    /// `of get name(params) async : before { ... }`
    fn routine(&mut self, line: u32) -> Expr {
        let of = if self.class() == Some(Class::Type) { self.bump() } else { b"" };
        self.accept(Class::Modifier);
        let name = self.bump();
        while self.accept(Class::Modifier) {}
        let params = self.items(Bracket::Params);
        while self.accept(Class::Modifier) {}
        let before = if self.accept(Class::Colon) { self.listed() } else { Vec::new() };
        let code = self.code(Bracket::Block, ANY);
        routine(of, name, params, before, code, line, self.line)
    }

    /// What a function does: a block, or the value after `=>`.
    fn code(&mut self, bracket: Bracket, least: u8) -> Option<Code> {
        if self.class() != Some(Class::Arrow) {
            return self.block(bracket).map(Code::Block);
        }
        let other = self.bump() == b"=";
        self.starts().then(|| self.expression(least)).map(|value| if other { Code::Other(value) } else { Code::Value(value) })
    }

    /// `a.named(b)` in an `enum`
    fn item(&mut self, line: u32) -> Expr {
        let name = self.bump();
        let mut named = None;
        loop {
            match self.class() {
                Some(Class::Postfix) => {
                    self.bump();
                }
                Some(Class::Dot) => {
                    self.bump();
                    named = (self.class() == Some(Class::Name)).then(|| self.bump());
                }
                _ => break,
            }
        }
        let args = self.opens(Bracket::Call).then(|| self.items(Bracket::Call));
        item(name, named, args, line, self.line)
    }

    /// What stands in a bracket, from its opening token on, with the items
    /// between each `;` or `in` apart, and whether there is an `in`.
    fn parts(&mut self, bracket: Bracket) -> (bool, Vec<Vec<Expr>>) {
        let (mut walks, mut parts) = (false, vec![Vec::new()]);
        if !self.accept(Class::Open(bracket)) {
            return (walks, parts);
        }
        loop {
            match self.class() {
                None | Some(Class::Close(_)) => break,
                // `{a, b}` among parameters
                Some(Class::Open(Bracket::Named)) => {
                    let items = self.items(Bracket::Named);
                    parts.last_mut().expect("there is a first part").extend(items);
                    continue;
                }
                Some(class @ (Class::End | Class::Colon)) => {
                    walks |= class == Class::Colon;
                    parts.push(Vec::new());
                }
                _ => {
                    if let Some(item) = self.annotation().or_else(|| self.element()) {
                        parts.last_mut().expect("there is a first part").push(item);
                        continue;
                    }
                }
            }
            self.at += 1;
        }
        self.accept(Class::Close(bracket));
        (walks, parts)
    }

    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        if !self.accept(Class::Open(bracket)) {
            return items;
        }
        loop {
            match self.class() {
                None | Some(Class::Close(_)) => break,
                Some(Class::Open(Bracket::Named)) => {
                    items.extend(self.items(Bracket::Named));
                    continue;
                }
                Some(Class::End | Class::Colon) => {}
                _ => {
                    if let Some(item) = self.annotation().or_else(|| self.element()) {
                        items.push(item);
                        continue;
                    }
                }
            }
            self.at += 1;
        }
        self.accept(Class::Close(bracket));
        items
    }

    /// A value in a bracket, or an `if` or a `for` that has some.
    fn element(&mut self) -> Option<Expr> {
        let line = self.here();
        if self.class() != Some(Class::Keyword) || self.starts() {
            return self.starts().then(|| self.expression(ANY));
        }
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let nothing = Expr::nothing(line, line);
        let node = if self.accept_word(b"if") {
            let test = self.test();
            let mut arms = vec![(Some(test), self.element().unwrap_or(nothing))];
            if self.accept_word(b"else") {
                arms.push((None, self.element().unwrap_or_else(|| Expr::nothing(line, line))));
            }
            Some(Node::Branch(arms))
        } else if matches!(self.text(), [b'f', b'o', b'r'] | [b'a', b'w', ..]) {
            self.bump();
            let (walks, head) = self.parts(Bracket::Head);
            let value = self.element().unwrap_or(nothing);
            Some(collected(walks, head, value, line))
        } else {
            None
        };
        self.depth -= 1;
        node.map(|node| self.expr(node, line))
    }

    /// What an `if` or its like tests.
    fn test(&mut self) -> Expr {
        let line = self.here();
        let items = self.items(Bracket::Head);
        Expr::list(items, false, line, self.line)
    }

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let node = match word {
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
            b"switch" => {
                let of = self.test();
                let items = self.block(Bracket::Block).unwrap_or_default();
                return switched(of, items, line, self.line);
            }
            b"try" => {
                let mut found = Try { body: self.braced(), handlers: Vec::new(), last: None };
                loop {
                    let of = (self.class() == Some(Class::Keyword) && self.catches()).then(|| self.bump());
                    let catches = self.accept_word(b"catch");
                    if of.is_none() && !catches {
                        break;
                    }
                    let names = if catches { self.items(Bracket::Head) } else { Vec::new() };
                    found.handlers.push(handler(of, names, self.braced()));
                }
                found.last = self.accept_word(b"finally").then(|| self.braced());
                Node::Try(Box::new(found))
            }
            b"return" => Node::Return(self.starts().then(|| Box::new(self.expression(ANY)))),
            b"class" | b"mixin" | b"enum" => self.header(line),
            _ if word.starts_with(b"extension") => self.header(line),
            _ if word.starts_with(b"yield") => Node::Merge(if self.starts() { vec![self.expression(ANY)] } else { Vec::new() }),
            _ => {
                let (walks, head) = self.parts(Bracket::Head);
                looped(walks, head, self.body(), line)
            }
        };
        self.expr(node, line)
    }

    /// `Name<T> extends Base { ... }`
    fn header(&mut self, line: u32) -> Node {
        let name = (self.class() == Some(Class::Declared)).then(|| self.bump());
        let (mut params, mut bases) = (None, Vec::new());
        loop {
            match self.class() {
                Some(Class::Open(Bracket::Params)) => params = Some(self.items(Bracket::Params)),
                Some(Class::Type) => {
                    let at = self.here();
                    bases.push(kind(self.bump(), at));
                }
                Some(Class::Modifier | Class::Comma) => {
                    self.bump();
                }
                Some(Class::Keyword) if matches!(self.text(), b"extends" | b"implements" | b"with" | b"on" | b"=") => {
                    self.bump();
                }
                _ => break,
            }
        }
        let body = self.block(Bracket::Members).unwrap_or_default();
        header(name, params, bases, body, line)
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
                Class::Infix(Level::Match) if least == ANY => {
                    let op = self.bump();
                    let right = self.expression(ANY + 1);
                    matched(op, left, right)
                }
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
                Class::Implied | Class::Cascade if CASCADE >= least => self.section(left),
                Class::Choice if CHOICE >= least => {
                    self.bump();
                    let chosen = self.expression(ANY);
                    self.accept(Class::Otherwise);
                    let other = self.expression(CHOICE);
                    Expr::choice(left, chosen, other)
                }
                Class::Infix(level) if level != Level::Match && power(level) >= least => {
                    self.bump();
                    let right = self.expression(power(level) + u8::from(level != Level::Null));
                    Expr::infix(left, right)
                }
                Class::Postfix => {
                    let op = self.bump();
                    left.marked(op, line, self.line)
                }
                Class::Dot => {
                    self.bump();
                    let at = self.here();
                    if self.class() == Some(Class::Name) { member(left, self.bump(), at) } else { left }
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    call(left, args, self.line)
                }
                Class::Open(Bracket::Index) => {
                    let inner = self.items(Bracket::Index);
                    self.expr(Node::Index(Box::new(left), inner), line)
                }
                // `A(b: var c)` in a pattern
                Class::Open(Bracket::Fields) => {
                    let items = self.items(Bracket::Fields);
                    self.expr(Node::Merge(items), line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// `..a.b(c)[d] = e`
    fn section(&mut self, base: Expr) -> Expr {
        let mut steps = Vec::new();
        let at = self.here();
        if let Some(word) = self.bump().rsplit(|byte| *byte == b'.').next().filter(|word| !word.is_empty()) {
            steps.push(Step::Member(word.trim_ascii().to_vec(), at));
        }
        loop {
            match self.class() {
                Some(Class::Dot) => {
                    self.bump();
                    let at = self.here();
                    if self.class() == Some(Class::Name) {
                        steps.push(Step::Member(self.bump().to_vec(), at));
                    }
                }
                Some(Class::Open(Bracket::Call)) => {
                    let args = self.items(Bracket::Call);
                    steps.push(Step::Call(args, self.line));
                }
                Some(Class::Open(Bracket::Index)) => {
                    let inner = self.items(Bracket::Index);
                    steps.push(Step::Index(inner, self.line));
                }
                Some(Class::Postfix) => {
                    self.bump();
                }
                _ => break,
            }
        }
        let value = (self.class() == Some(Class::Assign)).then(|| {
            let op = self.bump();
            (op, self.expression(CHOICE))
        });
        cascade(base, steps, value, self.line)
    }

    /// The strings that stand side by side.
    fn strings(&mut self) -> Node {
        let mut parts = Vec::new();
        loop {
            match self.class() {
                Some(Class::Text) => {
                    self.bump();
                }
                Some(Class::Quote) => {
                    self.bump();
                    while !self.accept(Class::Unquote) && self.class().is_some() {
                        let line = self.here();
                        match self.class() {
                            Some(Class::Reference) => parts.push(reference(self.bump(), line)),
                            Some(Class::Open(Bracket::Code)) => {
                                let items = self.block(Bracket::Code).unwrap_or_default();
                                parts.push(interpolated(items, line, self.line));
                            }
                            _ => {
                                self.bump();
                            }
                        }
                    }
                }
                _ => return Node::Merge(parts),
            }
        }
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Name) => name(self.bump()),
            Some(Class::Key | Class::Declared) => return declared(self.bump(), line),
            Some(Class::Text | Class::Quote) => self.strings(),
            Some(Class::Prefix) => {
                let op = self.bump();
                return self.expression(PREFIX).marked(op, line, self.line);
            }
            Some(Class::Type) => {
                let of = self.bump();
                if self.class() == Some(Class::Declared) {
                    let at = self.here();
                    return typed(of, self.bump(), line, at);
                }
                Node::Constant
            }
            Some(Class::Open(Bracket::Params)) => {
                let params = self.items(Bracket::Params);
                while self.accept(Class::Modifier) {}
                let code = self.code(Bracket::Closure, VALUE);
                return closure(params, code, line, self.line);
            }
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return Expr::list(items, false, line, self.line);
            }
            Some(Class::Open(bracket)) => Node::Merge(self.items(bracket)),
            Some(Class::Select) => {
                self.bump();
                let of = self.test();
                let items = self.cases();
                return switched(of, items, line, self.line);
            }
            Some(Class::Keyword) => {
                self.bump();
                let value = self.starts().then(|| self.expression(VALUE));
                return thrown(value, line, self.line);
            }
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.expr(node, line)
    }

    /// `{ a => b, c when d => e }`, as the labels and the statements of a
    /// `switch`.
    fn cases(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        if !self.accept(Class::Open(Bracket::Cases)) {
            return items;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if !self.starts() {
                self.at += 1;
                continue;
            }
            let line = self.here();
            let test = self.expression(ANY);
            items.push(label(Some(test), line, self.line));
            if self.accept(Class::Arrow) && self.starts() {
                items.push(self.expression(ANY));
            }
        }
        self.accept(Class::Close(Bracket::Cases));
        items
    }
}
