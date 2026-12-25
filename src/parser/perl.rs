//! Perl from tokens: statements, and one expression parser over the precedence
//! table of the language.
//!
//! `perl_tokens` has decided what every token is where it stands, so nothing
//! here looks ahead. What the tree means is in `perl_record.rs`;
//! `src/deep_facts/perl.rs` builds the same tree off the CST. The code in a text
//! is read by this parser for both.

use super::d_tree::{Expr, Node, Try};
use super::fortran::MAX_DEPTH;
use super::perl_record::Writer;
use super::perl_tree::{
    apply, assign, attempt, block, call, class, declared, dynamic, element, followed, glob, handler, indirect, inside, listed, logical, looped,
    marked, matched, modified, package, packaged, repeated, required, routine, sent, used, variable, word, Items, TOPIC,
};
use super::Parser;
use crate::lexer::perl_scan::{codes, is_word, Level, Quote};
use crate::lexer::perl_tokens::{cut, Bracket, Class, Token};
use std::collections::{HashMap, VecDeque};

/// How tightly what is no infix operator holds, among the levels of `power`.
const ANY: u8 = 0;
const VALUE: u8 = 1;
const CHOICE: u8 = 2;
const UNARY: u8 = 9;
const PREFIX: u8 = 14;
const MY: u8 = 16;

/// How tightly an operator holds its sides. `or` and `and` stand outside of any
/// list.
fn power(level: Level) -> Option<u8> {
    Some(match level {
        Level::Or | Level::And => return None,
        Level::Range => 3,
        Level::Either => 4,
        Level::Both => 5,
        Level::Bits => 6,
        Level::Equal => 7,
        Level::Compare => 8,
        Level::Shift => 10,
        Level::Plus => 11,
        Level::Times => 12,
        Level::Bind => 13,
        Level::Power => 15,
    })
}

fn lines_in(text: &[u8]) -> u32 {
    text.iter().filter(|byte| **byte == b'\n').count() as u32
}

/// The texts of a source, and where the lines of each here-document are.
pub(crate) struct Texts<'a> {
    src: &'a [u8],
    /// By the start of its `<<A`: from where to where, and on which line.
    bodies: HashMap<usize, (usize, usize, u32)>,
}

impl<'a> Texts<'a> {
    pub(crate) fn new(src: &'a [u8], tokens: &[Token]) -> Texts<'a> {
        let (mut bodies, mut waiting, mut line, mut last) = (HashMap::new(), VecDeque::new(), 1, Class::Semi);
        for token in tokens {
            let text = &src[token.start..token.end];
            match token.class {
                Class::Text if text.starts_with(b"<<") => waiting.push_back(token.start),
                Class::Body => bodies.extend(waiting.pop_front().map(|start| (start, (token.start, token.end, line)))),
                _ if last == Class::Body => waiting.clear(),
                _ => {}
            }
            last = token.class;
            line += lines_in(text);
        }
        Texts { src, bodies }
    }

    /// The code from `start` to `end` of a text.
    fn code(&self, (start, end): (usize, usize), line: u32, depth: u32) -> Vec<Expr> {
        let src = &self.src[start..end];
        if src.len() > 1 && src[0] == b'$' && !src[1].is_ascii_digit() && src[1..].iter().all(|byte| is_word(*byte)) {
            return vec![variable(src, line)];
        }
        let tokens = cut(src);
        let texts = Texts::new(src, &tokens);
        Reader::new(&texts, tokens, line, depth + 1).program()
    }

    fn codes(&self, spans: Vec<(usize, usize)>, from: usize, mut line: u32, depth: u32) -> Vec<Expr> {
        let (mut found, mut at) = (Vec::new(), from);
        for (start, end) in spans {
            line += lines_in(&self.src[at.min(start)..start]);
            at = start;
            found.append(&mut self.code((start, end), line, depth));
        }
        found
    }

    /// What the text from `start` to `end` says or reads.
    pub(crate) fn read(&self, (start, end): (usize, usize), line: u32, depth: u32) -> Expr {
        let text = &self.src[start..end];
        let last = line + lines_in(text);
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, last);
        }
        let merge = |items: Vec<Expr>| Expr::new(Node::Merge(items), line, last);
        if let Some((from, to, at)) = self.bodies.get(&start).copied() {
            let spans = if text.contains(&b'\'') { Vec::new() } else { codes(self.src, (from, to), false) };
            return merge(self.codes(spans, from, at, depth));
        }
        if text[0] == b'<' {
            let inner = text[1..].strip_suffix(b">").unwrap_or_default();
            let of = inner.strip_prefix(b"$").unwrap_or(inner);
            let spans = codes(&self.src[..end], (start + 1, end - 1), false);
            let given = self.codes(spans, start, line, depth);
            return if inner == b"<>" || of.iter().all(|byte| is_word(*byte) || *byte == b':') {
                apply(b"readline", given, line, last)
            } else {
                merge(given)
            };
        }
        let Some(quote) = Quote::at(&self.src[..end], start) else { return Expr::nothing(line, last) };
        let first = &self.src[quote.first.0..quote.first.1];
        if quote.does == b'w' {
            let words = first.split(|byte| byte.is_ascii_whitespace()).filter(|word| !word.is_empty());
            return merge(words.map(|word| Expr::new(says(word), line, last)).collect());
        }
        let found = self.codes(quote.codes(&self.src[..end]), start, line, depth);
        match quote.does {
            b'`' => apply(b"readpipe", found, line, last),
            b's' | b'y' if quote.writes(&self.src[..end]) => {
                let topic = Expr::new(Node::Name(TOPIC.to_string()), line, line);
                Expr::new(Node::Assign(Box::new(topic), Box::new(merge(found)), true), line, last)
            }
            b'\'' | b'"' if found.is_empty() => Expr::new(says(first), line, last),
            _ => merge(found),
        }
    }
}

fn says(text: &[u8]) -> Node {
    Node::Text(String::from_utf8_lossy(text).into_owned())
}

struct Reader<'a, 't> {
    texts: &'t Texts<'a>,
    toks: Vec<(Token, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_perl(&mut self) {
        let tokens = cut(self.src);
        let texts = Texts::new(self.src, &tokens);
        let items = Reader::new(&texts, tokens, 1, 0).program();
        let line = 1 + lines_in(self.src);
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &Expr::body(items, 1, line));
    }
}

impl<'a, 't> Reader<'a, 't> {
    fn new(texts: &'t Texts<'a>, tokens: Vec<Token>, from: u32, depth: u32) -> Reader<'a, 't> {
        let (mut toks, mut line) = (Vec::new(), from);
        for token in tokens {
            if !matches!(token.class, Class::Blank | Class::Comment | Class::Body) {
                toks.push((token, line));
            }
            line += lines_in(&texts.src[token.start..token.end]);
        }
        Reader { texts, toks, at: 0, depth, line: from }
    }

    fn program(mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.at < self.toks.len() {
            items.append(&mut self.statements());
            self.at += 1;
        }
        packaged(items)
    }

    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|(token, _)| token.class)
    }

    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |(token, _)| &self.texts.src[token.start..token.end])
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line)| *line)
    }

    fn bump(&mut self) -> &'a [u8] {
        let text = self.text();
        if let Some((_, line)) = self.toks.get(self.at) {
            self.line = line + lines_in(text);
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

    /// The text of the next token if it is a `class`.
    fn take(&mut self, class: Class) -> Option<&'a [u8]> {
        (self.class() == Some(class)).then(|| self.bump())
    }

    fn accept_word(&mut self, words: &[&[u8]]) -> bool {
        self.class() == Some(Class::Keyword) && words.contains(&self.text()) && self.accept(Class::Keyword)
    }

    fn expr(&self, node: Node, line: u32) -> Expr {
        Expr::new(node, line, self.line)
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Open(bracket)) => matches!(bracket, Bracket::Group | Bracket::List | Bracket::Hash | Bracket::Block),
            Some(Class::Name | Class::Declared | Class::Glob | Class::Cast | Class::Constant | Class::Key) => true,
            Some(Class::Text | Class::Broken | Class::Owner | Class::Require | Class::Modifier) => true,
            Some(Class::Bare | Class::Called | Class::Unary | Class::List | Class::Indirect) => true,
            Some(Class::Prefix | Class::My | Class::Return | Class::Not | Class::Closure | Class::Do | Class::Eval) => true,
            _ => false,
        }
    }

    /// The statements up to the end of the block, which is left standing.
    fn statements(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.class() == Some(Class::Keyword) || self.starts() {
                items.push(self.statement());
            } else {
                self.at += 1;
            }
        }
        items
    }

    /// The statements in the bracket that opens here, if it does.
    fn lines(&mut self, bracket: Bracket) -> Option<Vec<Expr>> {
        self.accept(Class::Open(bracket)).then(|| {
            let items = self.statements();
            self.accept(Class::Close(bracket));
            packaged(items)
        })
    }

    /// The block of a clause.
    fn body(&mut self) -> Expr {
        let line = self.here();
        match self.lines(Bracket::Block) {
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
        let found = if self.class() == Some(Class::Keyword) { self.keyword(line) } else { self.simple(line) };
        self.depth -= 1;
        found
    }

    /// `values if test`
    fn simple(&mut self, line: u32) -> Expr {
        let mut found = self.value();
        while let Some(word) = self.take(Class::Tail) {
            let test = self.value();
            found = modified(found, word, test, line, self.line);
        }
        found
    }

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump();
        let node = match word {
            b"package" | b"class" => {
                let name = self.take(Class::Title).unwrap_or_default();
                while matches!(self.class(), Some(Class::Constant | Class::Modifier)) {
                    self.bump();
                }
                let body = self.lines(Bracket::Block);
                return package(name, body, line, self.line);
            }
            b"use" | b"no" => {
                let name = self.take(Class::Module);
                let args = self.values();
                return used(word, name, args, line, self.line);
            }
            b"my" | b"our" | b"local" | b"state" | b"field" => {
                self.accept(Class::Modifier);
                return self.simple(line);
            }
            b"if" | b"unless" => {
                let mut arms = Vec::new();
                loop {
                    let test = self.head();
                    arms.push((Some(test), self.body()));
                    if !self.accept_word(&[b"elsif"]) {
                        break;
                    }
                }
                if self.accept_word(&[b"else"]) {
                    arms.push((None, self.body()));
                }
                Node::Branch(arms)
            }
            b"while" | b"until" => {
                let test = self.head();
                let body = self.turn();
                repeated(test, body)
            }
            b"for" | b"foreach" => {
                self.accept(Class::My);
                self.accept(Class::Modifier);
                let at = self.here();
                let name = self.take(Class::Name).map(|name| variable(name, at));
                let name = name.or_else(|| self.take(Class::Declared).map(|name| declared(name, at)));
                let mut heads = Vec::new();
                while self.class() == Some(Class::Open(Bracket::Group)) {
                    heads.push(self.pieces(Bracket::Group));
                }
                let body = self.turn();
                looped(name, heads, body, line)
            }
            b"else" | b"continue" | b"BEGIN" | b"END" | b"INIT" | b"CHECK" | b"UNITCHECK" | b"ADJUST" | b"defer" => {
                Node::Body(vec![self.body()])
            }
            b"try" => {
                let mut parts = Try { body: self.body(), handlers: Vec::new(), last: None };
                loop {
                    if self.accept_word(&[b"catch"]) {
                        let head = self.items(Bracket::Group);
                        parts.handlers.push(handler(head, self.body()));
                    } else if self.accept_word(&[b"finally"]) {
                        parts.last = Some(self.body());
                    } else {
                        break;
                    }
                }
                Node::Try(Box::new(parts))
            }
            b"elsif" | b"catch" | b"finally" => Node::Constant,
            _ => {
                let name = self.take(Class::Routine);
                return self.routine(name, line);
            }
        };
        self.expr(node, line)
    }

    /// `(test)`
    fn head(&mut self) -> Expr {
        let line = self.here();
        let items = self.items(Bracket::Group);
        listed(items, line, self.line)
    }

    /// The body of a loop, with what its `continue` does after it.
    fn turn(&mut self) -> Expr {
        let line = self.here();
        let body = self.body();
        if !self.accept_word(&[b"continue"]) {
            return body;
        }
        let last = self.body();
        self.expr(Node::Body(vec![body, last]), line)
    }

    /// What follows the name of a `sub`.
    fn routine(&mut self, name: Option<&[u8]>, line: u32) -> Expr {
        let mut params = Vec::new();
        loop {
            match self.class() {
                Some(Class::Modifier) => drop(self.bump()),
                Some(Class::Open(Bracket::Params)) => params.append(&mut self.items(Bracket::Params)),
                _ => break,
            }
        }
        let body = self.lines(Bracket::Block);
        routine(name, params, body, line, self.line)
    }

    /// What stands in a bracket, from its opening token on, cut at each `;`.
    fn pieces(&mut self, bracket: Bracket) -> Vec<Vec<Expr>> {
        let mut pieces = vec![Vec::new()];
        if !self.accept(Class::Open(bracket)) {
            return pieces;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            if self.accept(Class::Semi) {
                pieces.push(Vec::new());
            } else if self.starts() {
                let mut found = self.values();
                if let Some(piece) = pieces.last_mut() {
                    piece.append(&mut found);
                }
            } else {
                self.at += 1;
            }
        }
        self.accept(Class::Close(bracket));
        pieces
    }

    fn items(&mut self, bracket: Bracket) -> Vec<Expr> {
        self.pieces(bracket).into_iter().flatten().collect()
    }

    fn list(&mut self) -> Vec<Expr> {
        let mut items = Items::default();
        while self.starts() {
            items.push(self.expression(ANY));
            while let Some(comma) = self.take(Class::Comma) {
                items.separate(comma);
            }
        }
        items.done()
    }

    /// A list, or the lists that `or` and `and` join.
    fn values(&mut self) -> Vec<Expr> {
        let line = self.here();
        let items = self.list();
        if !matches!(self.class(), Some(Class::Infix(Level::Or | Level::And))) {
            return items;
        }
        let left = listed(items, line, self.line);
        vec![self.joined(left, false)]
    }

    /// What follows `left`: `or` and `and`, or only the `and`s.
    fn joined(&mut self, mut left: Expr, tight: bool) -> Expr {
        while let Some(Class::Infix(level @ (Level::Or | Level::And))) = self.class() {
            if tight && level == Level::Or {
                break;
            }
            self.bump();
            let line = self.here();
            let items = self.list();
            let mut right = listed(items, line, self.line);
            if level == Level::Or {
                right = self.joined(right, true);
            }
            left = logical(left, right);
        }
        left
    }

    fn value(&mut self) -> Expr {
        let line = self.here();
        let items = self.values();
        listed(items, line, self.line)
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
                Class::Infix(level) => match power(level).filter(|power| *power >= least) {
                    Some(power) => {
                        self.bump();
                        let right = self.expression(power + u8::from(level != Level::Power));
                        combined(level, left, right)
                    }
                    None => break,
                },
                Class::Postfix => {
                    let op = self.bump();
                    left.marked(op, line, self.line)
                }
                Class::Every => {
                    self.bump();
                    left
                }
                Class::Arrow => {
                    self.bump();
                    self.sent(left)
                }
                Class::Open(Bracket::Call) => {
                    let args = self.items(Bracket::Call);
                    call(left, args, self.line)
                }
                Class::Open(bracket @ (Bracket::Index | Bracket::Field)) => {
                    let from = self.toks[self.at].0.start;
                    let inner = self.items(bracket);
                    let to = self.toks[self.at - 1].0.end;
                    element(left, &self.texts.src[from..to], inner, self.line)
                }
                _ => break,
            };
        }
        self.depth -= 1;
        left
    }

    /// What follows `->`.
    fn sent(&mut self, base: Expr) -> Expr {
        let at = self.here();
        match self.class() {
            Some(class @ (Class::Method | Class::Sent)) => sent(base, self.bump(), class == Class::Sent, at),
            Some(Class::Name) => dynamic(base, variable(self.bump(), at)),
            Some(Class::Bare) => dynamic(base, word(self.bump(), at)),
            Some(Class::Cast) => {
                let method = self.followed();
                dynamic(base, method)
            }
            _ => base,
        }
    }

    /// `@$a`, `@{ ... }`
    fn followed(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let cast = self.bump();
        let at = self.here();
        let inner = match self.class() {
            Some(Class::Name) => variable(self.bump(), at),
            Some(Class::Declared) => declared(self.bump(), at),
            Some(Class::Cast) => self.followed(),
            Some(Class::Open(Bracket::Deref)) => {
                let items = self.lines(Bracket::Deref).unwrap_or_default();
                inside(items, at, self.line)
            }
            _ => Expr::nothing(at, at),
        };
        self.depth -= 1;
        followed(cast, inner, line, self.line)
    }

    /// The class after `new`, with what it is given.
    fn made(&mut self) -> Option<Expr> {
        let line = self.here();
        let class = match self.class()? {
            Class::Owner | Class::Bare | Class::List => return Some(self.operand()),
            Class::Called => class(self.bump(), line),
            Class::Name => variable(self.bump(), line),
            Class::Declared => declared(self.bump(), line),
            _ => return None,
        };
        if self.class() != Some(Class::Open(Bracket::Call)) {
            return Some(class);
        }
        let args = self.items(Bracket::Call);
        Some(Expr::call(class, args, self.line))
    }

    fn operand(&mut self) -> Expr {
        let line = self.here();
        if !self.starts() {
            return Expr::nothing(line, line);
        }
        let node = match self.class() {
            Some(Class::Name) => return variable(self.bump(), line),
            Some(Class::Declared) => return declared(self.bump(), line),
            Some(Class::Glob) => return glob(self.bump(), line),
            Some(Class::Owner) => return class(self.bump(), line),
            Some(Class::Bare) => return word(self.bump(), line),
            Some(Class::Key) => says(self.bump()),
            Some(Class::Cast) => return self.followed(),
            Some(Class::Text) => {
                let found = self.toks.get(self.at).map_or((0, 0), |(token, _)| (token.start, token.end));
                self.bump();
                return self.texts.read(found, line, self.depth);
            }
            Some(Class::Called) => {
                let name = self.bump();
                if self.class() != Some(Class::Open(Bracket::Call)) {
                    return word(name, line);
                }
                let args = self.items(Bracket::Call);
                return apply(name, args, line, self.line);
            }
            Some(Class::Unary) => {
                let name = self.bump();
                let arg = self.expression(UNARY);
                return apply(name, vec![arg], line, self.line);
            }
            Some(Class::List) => {
                let name = self.bump();
                let args = self.list();
                return apply(name, args, line, self.line);
            }
            Some(Class::Indirect) => {
                let method = self.bump();
                let class = self.made();
                return indirect(method, class, line, self.line);
            }
            Some(Class::Require) => return required(self.bump(), line, self.line),
            Some(Class::Prefix) => {
                let op = self.bump();
                let inner = self.expression(PREFIX);
                return marked(op, inner, line, self.line);
            }
            Some(Class::My) => {
                self.bump();
                let inner = self.expression(MY);
                return inner.marked(b"", line, self.line);
            }
            Some(Class::Return) => {
                self.bump();
                let (at, items) = (self.here(), self.list());
                Node::Return((!items.is_empty()).then(|| Box::new(listed(items, at, self.line))))
            }
            Some(Class::Not) => {
                self.bump();
                let (at, items) = (self.here(), self.list());
                return listed(items, at, self.line);
            }
            Some(Class::Closure) => {
                self.bump();
                return self.routine(None, line);
            }
            Some(Class::Do) => {
                self.bump();
                return self.body();
            }
            Some(Class::Eval) => {
                self.bump();
                attempt(self.body())
            }
            Some(Class::Open(Bracket::Block)) => {
                let items = self.lines(Bracket::Block).unwrap_or_default();
                return block(items, line, self.line);
            }
            Some(Class::Open(Bracket::Group)) => {
                let items = self.items(Bracket::Group);
                return listed(items, line, self.line);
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

/// `left op right`
pub(crate) fn combined(level: Level, left: Expr, right: Expr) -> Expr {
    match level {
        Level::Either | Level::Both => logical(left, right),
        Level::Bind => matched(left, right),
        _ => Expr::infix(left, right),
    }
}
