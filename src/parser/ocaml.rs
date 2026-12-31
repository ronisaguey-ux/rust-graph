//! The lexer-side reader of OCaml: one pass over the tokens of the shared
//! cutter, from which it builds the lines of `ocaml_tree.rs`.
//!
//! A chain is read up to the word or the bracket that no value goes on with. A
//! `let ... in` holds all that follows it, so its lines are read in a loop: a
//! function with hundreds of them is no deeper than one with two.

use super::fortran::MAX_DEPTH;
use super::ocaml_record::Writer;
use super::ocaml_tree::{
    binding, block, chain, class_type, field, group, label_name, list, member, opened, operator_name, packed, params, pattern, Arm, Bit, Class as Object, Expr, Module, Mould, Node, Part,
    Pattern, Piece, Shape,
};
use super::Parser;
use crate::lexer::ocaml_tokens::{is_word_operator, Bracket, Class, Cutter};

struct Token {
    class: Class,
    start: usize,
    end: usize,
    line: u32,
    end_line: u32,
}

struct Reader<'s> {
    src: &'s [u8],
    toks: Vec<Token>,
    at: usize,
    depth: u32,
    /// The last line of the last token read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_ocaml(&mut self) {
        let (mut cutter, mut toks) = (Cutter::default(), Vec::with_capacity(self.src.len() / 6));
        let (mut start, mut line) = (0, 1);
        while start < self.src.len() {
            let (class, end) = cutter.next(self.src, start);
            let next_line = match class {
                Class::Blank | Class::Comment | Class::Attribute | Class::Text | Class::Broken => {
                    line + self.src[start..end].iter().filter(|&&byte| byte == b'\n').count() as u32
                }
                _ => line,
            };
            if !matches!(class, Class::Blank | Class::Comment | Class::Attribute) {
                toks.push(Token { class, start, end, line, end_line: next_line });
            }
            line = next_line;
            start = end;
        }
        let mut reader = Reader { src: self.src, toks, at: 0, depth: 0, line: 1 };
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            let before = reader.at;
            reader.items(&mut items);
            if reader.at == before {
                reader.bump();
            }
        }
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &items);
    }
}

impl<'s> Reader<'s> {
    fn class(&self) -> Option<Class> {
        self.toks.get(self.at).map(|token| token.class)
    }

    fn text_at(&self, at: usize) -> &'s [u8] {
        self.toks.get(at).map_or(&[], |token| &self.src[token.start..token.end])
    }

    fn text(&self) -> &'s [u8] {
        self.text_at(self.at)
    }

    fn string(&self) -> String {
        String::from_utf8_lossy(self.text()).into_owned()
    }

    /// The line of the token that comes next.
    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |token| token.line)
    }

    #[inline]
    fn bump(&mut self) {
        if let Some(token) = self.toks.get(self.at) {
            self.line = token.end_line;
            self.at += 1;
        }
    }

    fn accept(&mut self, class: Class) -> bool {
        let found = self.class() == Some(class);
        if found {
            self.bump();
        }
        found
    }

    /// The keyword that comes next, `let*` as `let`.
    fn word(&self) -> &'s [u8] {
        self.word_at(self.at)
    }

    fn word_at(&self, at: usize) -> &'s [u8] {
        match self.toks.get(at).map(|token| token.class) {
            Some(Class::Keyword) => {
                let text = self.text_at(at);
                if text.last().is_some_and(u8::is_ascii_lowercase) {
                    text
                } else {
                    &text[..text.iter().position(|byte| !byte.is_ascii_lowercase()).unwrap_or(text.len())]
                }
            }
            _ => &[],
        }
    }

    fn accept_word(&mut self, word: &[u8]) -> bool {
        let found = self.word() == word;
        if found {
            self.bump();
        }
        found
    }

    fn is_operator(&self, text: &[u8]) -> bool {
        self.class() == Some(Class::Operator) && self.text() == text
    }

    fn accept_operator(&mut self, text: &[u8]) -> bool {
        let found = self.is_operator(text);
        if found {
            self.bump();
        }
        found
    }

    /// Past the bracket that closes what is open, whatever stands before it.
    fn close(&mut self, bracket: Bracket) {
        let mut depth = 0;
        while let Some(class) = self.class() {
            match class {
                Class::Open(_) => depth += 1,
                Class::Close(found) if depth == 0 => {
                    if found == bracket {
                        self.bump();
                    }
                    return;
                }
                Class::Close(_) => depth -= 1,
                _ => {}
            }
            self.bump();
        }
    }

    // ---- structure ----

    /// The lines of a file, a `struct` or a `sig`, up to what is none.
    fn items(&mut self, out: &mut Vec<Expr>) {
        while let Some(class) = self.class() {
            let before = self.at;
            match class {
                Class::Stop => self.bump(),
                Class::Keyword => match self.item() {
                    Some(item) => out.push(item),
                    None if self.at == before => return,
                    None => {}
                },
                _ => {
                    let made = self.sequence();
                    if self.at > before {
                        out.push(made);
                    }
                }
            }
            if self.at == before {
                return;
            }
        }
    }

    fn item(&mut self) -> Option<Expr> {
        let line = self.here();
        let node = match self.word() {
            b"let" => {
                let (made, goes_on) = self.local();
                if !goes_on {
                    return Some(made);
                }
                let rest = self.sequence();
                return Some(block(vec![made, rest], line));
            }
            b"open" | b"include" => return Some(self.opened()),
            b"module" => return self.module(line),
            b"type" => {
                self.bump();
                self.declared();
                return None;
            }
            b"exception" => {
                self.exception();
                return None;
            }
            b"external" | b"val" => {
                let external = self.word() == b"external";
                self.bump();
                let name = self.value_name()?;
                if self.accept(Class::Colon) {
                    self.skip_type();
                }
                // `= "f"`, `= M.f`
                if self.accept_operator(b"=") && !self.accept(Class::Text) {
                    self.shape();
                }
                while self.accept(Class::Text) {}
                if external { Node::External(name) } else { Node::Declared(name) }
            }
            b"class" => return self.classes(line),
            b"end" | b"and" | b"in" | b"then" | b"else" | b"do" | b"done" | b"with" | b"of" | b"to" | b"downto" | b"as" | b"when"
            | b"method" | b"inherit" | b"initializer" | b"constraint" | b"virtual" | b"private" | b"mutable" | b"rec" | b"nonrec" => {
                return None;
            }
            b"functor" | b"sig" | b"struct" => return None,
            _ => return Some(self.sequence()),
        };
        Some(Expr::new(node, line, self.line))
    }

    /// `name`, `( + )`
    fn value_name(&mut self) -> Option<String> {
        if let Some(name) = self.operator_name() {
            return Some(name);
        }
        let name = self.string();
        self.accept(Class::Name).then_some(name)
    }

    /// `( + )`, `( let* )`, `( .%() )`
    fn operator_name(&mut self) -> Option<String> {
        let stands = |at: usize| match self.toks.get(at).map(|token| token.class) {
            Some(Class::Operator | Class::Prefix) => true,
            Some(Class::Mark) => true,
            Some(Class::Keyword) => is_word_operator(self.text_at(at)) || self.text_at(at).last().is_some_and(|byte| !byte.is_ascii_lowercase()),
            _ => false,
        };
        if self.class() != Some(Class::Open(Bracket::Group)) {
            return None;
        }
        let first = self.at + 1;
        let mut end = first;
        if self.toks.get(first).is_some_and(|token| token.class == Class::Dot) {
            // `( .%() )`, `( .%{;..}<- )`
            let class = |at: usize| self.toks.get(at).map(|token| token.class);
            let inner = if class(first + 2) == Some(Class::Semicolon) { 2 } else { 0 };
            if matches!((class(first + 1), class(first + 2 + inner)), (Some(Class::Open(_)), Some(Class::Close(_)))) {
                end = first + 3 + inner;
                end += usize::from(class(end) == Some(Class::Operator));
            }
        } else if stands(first) {
            end += 1;
        }
        if end == first || self.toks.get(end).is_none_or(|token| token.class != Class::Close(Bracket::Group)) {
            return None;
        }
        let name = operator_name((first..end).map(|at| self.text_at(at)));
        while self.at <= end {
            self.bump();
        }
        Some(name)
    }

    fn opened(&mut self) -> Expr {
        let line = self.here();
        let whole = self.word() == b"include";
        self.bump();
        if self.class() == Some(Class::Prefix) {
            self.bump();
        }
        let shape = self.shape();
        opened(shape, whole, line, self.line)
    }

    /// `module M (X : S) : T = ... and N = ...`
    fn module(&mut self, line: u32) -> Option<Expr> {
        self.bump();
        let kind = self.accept_word(b"type");
        self.accept_word(b"rec");
        self.joined(line, |reader, line| reader.module_binding(kind, line))
    }

    fn module_binding(&mut self, kind: bool, line: u32) -> Option<Expr> {
        let name = self.string();
        if !self.accept(Class::Upper) && !self.accept(Class::Name) && !self.accept(Class::Any) {
            return None;
        }
        while self.accept(Class::Open(Bracket::Group)) {
            self.module_group();
        }
        if self.accept(Class::Colon) {
            self.shape();
        }
        if !self.accept_operator(b"=") && !self.accept_operator(b":=") {
            return None;
        }
        let shape = self.shape();
        Some(Expr::new(Node::Module(Box::new(Module { name, kind, shape })), line, self.line))
    }

    /// A module expression or a module type.
    fn shape(&mut self) -> Shape {
        let mut shape = Shape::default();
        if self.depth >= MAX_DEPTH {
            return shape;
        }
        self.depth += 1;
        match self.class() {
            Some(Class::Upper | Class::Name) => {
                shape.path = Some(self.string());
                self.bump();
            }
            Some(Class::Any) => self.bump(),
            Some(Class::Open(Bracket::List)) => {
                self.bump();
                self.close(Bracket::List);
            }
            Some(Class::Open(Bracket::Group)) => {
                self.bump();
                shape = self.module_group();
            }
            Some(Class::Keyword) => match self.word() {
                b"struct" | b"sig" => {
                    self.bump();
                    self.items(&mut shape.items);
                    self.accept_word(b"end");
                }
                b"functor" => {
                    self.bump();
                    while self.accept(Class::Open(Bracket::Group)) {
                        self.module_group();
                    }
                }
                b"module" => {
                    self.bump();
                    self.accept_word(b"type");
                    self.accept_word(b"of");
                    shape = self.shape();
                }
                _ => {}
            },
            _ => {}
        }
        loop {
            match self.class() {
                Some(Class::Dot) => {
                    self.bump();
                    let name = self.string();
                    if self.accept(Class::Upper) || self.accept(Class::Name) {
                        shape.path = shape.path.map(|path| format!("{path}.{name}"));
                    }
                }
                Some(Class::Open(Bracket::Group)) => {
                    let line = self.here();
                    self.bump();
                    let given = self.module_group();
                    shape.give(given, line, self.line);
                }
                Some(Class::Keyword) if self.word() == b"with" => {
                    self.bump();
                    self.constraint();
                    while self.word() == b"and" && matches!(self.word_at(self.at + 1), b"type" | b"module") {
                        self.bump();
                        self.constraint();
                    }
                }
                Some(Class::Arrow) => {
                    self.bump();
                    shape = self.shape();
                }
                _ => break,
            }
        }
        self.depth -= 1;
        shape
    }

    /// `(M : S)`, `(val e : S)`, `()`, after its bracket.
    fn module_group(&mut self) -> Shape {
        let mut shape = Shape::default();
        if self.accept_word(b"val") {
            shape.given.push(self.sequence());
        } else if self.class() != Some(Class::Close(Bracket::Group)) {
            shape = self.shape();
        }
        while self.accept(Class::Colon) || self.accept(Class::Coerce) {
            self.shape();
        }
        self.close(Bracket::Group);
        shape
    }

    /// `type t = u`, `module N = P`, after a `with`.
    fn constraint(&mut self) {
        if self.accept_word(b"type") {
            self.skip_type();
            if self.accept_operator(b"=") || self.accept_operator(b":=") {
                self.accept_word(b"private");
                self.skip_type();
            }
            while self.accept_word(b"constraint") {
                self.equal_types();
            }
        } else if self.accept_word(b"module") {
            self.accept_word(b"type");
            self.shape();
            if self.accept_operator(b"=") || self.accept_operator(b":=") {
                self.shape();
            }
        }
    }

    /// `exception E of t`, `exception E = M.E`
    fn exception(&mut self) {
        self.bump();
        self.accept(Class::Upper);
        if self.accept(Class::Colon) || self.accept_word(b"of") {
            self.skip_type();
        } else if self.accept_operator(b"=") {
            self.shape();
        }
    }

    // ---- types, which say nothing ----

    /// What stands after a `type`.
    fn declared(&mut self) {
        while let Some(class) = self.class() {
            match class {
                Class::Bar | Class::Semicolon | Class::Prefix => self.bump(),
                Class::Operator if self.is_operator(b"=") => {
                    self.bump();
                    self.accept_word(b"private");
                    self.accept_word(b"external");
                }
                Class::Operator if !self.is_operator(b"<") => self.bump(),
                Class::Keyword if matches!(self.word(), b"private" | b"constraint" | b"nonrec" | b"and") => self.bump(),
                _ if !self.type_piece() => return,
                _ => {}
            }
        }
    }

    /// `'a = int`, after a `constraint`.
    fn equal_types(&mut self) {
        self.skip_type();
        self.accept_operator(b"=");
        self.skip_type();
    }

    fn skip_type(&mut self) {
        while self.type_piece() {}
    }

    /// Past one piece of a type, if one comes next.
    fn type_piece(&mut self) -> bool {
        match self.class() {
            Some(Class::Operator) if self.is_operator(b"<") => {
                self.bump();
                while self.type_piece() || self.accept(Class::Semicolon) {}
                self.accept_operator(b">");
            }
            Some(Class::Operator) if self.is_operator(b"*") => self.bump(),
            Some(Class::Keyword) => match self.word() {
                b"as" | b"of" | b"true" | b"false" => self.bump(),
                b"object" => {
                    self.bump();
                    self.object();
                }
                _ => return false,
            },
            Some(Class::Open(bracket)) => {
                self.bump();
                self.close(bracket);
            }
            Some(
                Class::Name | Class::Upper | Class::Dot | Class::Arrow | Class::TypeVar | Class::Any | Class::Tag | Class::Hash | Class::Label
                | Class::OptLabel | Class::Mark | Class::Dots | Class::Colon | Class::Text,
            ) => self.bump(),
            _ => return false,
        }
        true
    }

    /// `: t`, `: type a. t`, `:> t` after a name or a value.
    fn annotation(&mut self) {
        while self.accept(Class::Colon) || self.accept(Class::Coerce) {
            self.accept_word(b"type");
            self.skip_type();
        }
    }

    // ---- classes ----

    /// `class virtual ['a] c x = ... and d = ...`, `class type c = object ... end`
    fn classes(&mut self, line: u32) -> Option<Expr> {
        self.bump();
        let kind = self.accept_word(b"type");
        self.joined(line, |reader, line| if kind { reader.class_type(line) } else { reader.class_binding(line) })
    }

    /// What `read` makes of each binding between the `and`s.
    fn joined(&mut self, line: u32, read: impl Fn(&mut Self, u32) -> Option<Expr>) -> Option<Expr> {
        let mut out = Vec::from_iter(read(self, line));
        loop {
            let start = self.here();
            if !self.accept_word(b"and") {
                break;
            }
            out.extend(read(self, start));
        }
        match out.len() {
            0 | 1 => out.pop(),
            _ => Some(Expr::new(Node::Structure(out), line, self.line)),
        }
    }

    fn class_name(&mut self) -> Option<String> {
        self.accept_word(b"virtual");
        if self.accept(Class::Open(Bracket::List)) {
            self.close(Bracket::List);
        }
        let name = self.string();
        self.accept(Class::Name).then_some(name)
    }

    fn class_binding(&mut self, line: u32) -> Option<Expr> {
        let name = self.class_name()?;
        let bits = self.bits();
        self.annotation();
        if !self.accept_operator(b"=") {
            return None;
        }
        if self.accept(Class::Open(Bracket::List)) {
            self.close(Bracket::List);
        }
        let body = self.expression();
        Some(Expr::new(Node::Class(Box::new(Object { name, params: params(bits), body })), line, self.line))
    }

    fn class_type(&mut self, line: u32) -> Option<Expr> {
        let name = self.class_name()?;
        if !self.accept_operator(b"=") {
            return None;
        }
        while self.word() == b"let" {
            self.local();
        }
        let mut body = Expr::nothing(self.here(), self.here());
        loop {
            if self.word() == b"object" {
                let start = self.here();
                self.bump();
                let (own, items) = self.object();
                body = Expr::new(Node::Object(own, items), start, self.line);
            } else if !self.type_piece() {
                break;
            }
        }
        Some(class_type(name, body, line, self.line))
    }

    /// `(self) ... end`, after the `object`.
    fn object(&mut self) -> (Option<String>, Vec<Expr>) {
        let mut own = None;
        if self.accept(Class::Open(Bracket::Group)) {
            own = self.pattern_group().names.into_iter().next();
        }
        let mut items = Vec::new();
        if self.depth >= MAX_DEPTH {
            return (own, items);
        }
        self.depth += 1;
        while self.class().is_some() {
            let before = self.at;
            items.extend(self.member());
            if self.at == before {
                break;
            }
        }
        self.accept_word(b"end");
        self.depth -= 1;
        (own, items)
    }

    fn member(&mut self) -> Option<Expr> {
        let line = self.here();
        let word = self.word();
        if !matches!(word, b"method" | b"val" | b"inherit" | b"initializer" | b"constraint") {
            return None;
        }
        self.bump();
        if self.class() == Some(Class::Prefix) {
            self.bump();
        }
        let node = match word {
            b"initializer" => return Some(self.sequence()),
            b"constraint" => {
                self.equal_types();
                return None;
            }
            b"inherit" => {
                if self.accept(Class::Open(Bracket::List)) {
                    self.close(Bracket::List);
                }
                let base = self.expression();
                if self.accept_word(b"as") {
                    self.accept(Class::Name);
                }
                Node::Inherit(Box::new(base))
            }
            _ => {
                while matches!(self.word(), b"private" | b"virtual" | b"mutable") {
                    self.bump();
                }
                let bits = self.bits();
                self.annotation();
                let value = self.accept_operator(b"=").then(|| self.sequence());
                member(word == b"method", binding(bits, value, line, self.line))?
            }
        };
        Some(Expr::new(node, line, self.line))
    }

    // ---- patterns ----

    fn pattern(&mut self) -> Pattern {
        let line = self.here();
        let bits = self.bits();
        pattern(bits, line)
    }

    fn bits(&mut self) -> Vec<Bit> {
        let mut out = Vec::new();
        while let Some(class) = self.class() {
            let line = self.here();
            if let Some(name) = self.operator_name() {
                out.push(Bit { mould: Mould::Word(name), line });
                continue;
            }
            let mould = match class {
                Class::Name => Mould::Word(self.string()),
                Class::Upper => Mould::Upper,
                Class::Dot => Mould::Dot,
                Class::Hash => Mould::Hash,
                Class::Mark => Mould::Mark,
                Class::Label | Class::OptLabel => Mould::Label(label_name(self.text())),
                Class::Any | Class::Tag | Class::Number | Class::Text | Class::Char | Class::Broken | Class::TypeVar => Mould::Constant,
                Class::Comma | Class::Bar | Class::Dots => Mould::Joint,
                Class::Operator if matches!(self.text(), b"::" | b"-" | b"-." | b"+" | b"+.") => Mould::Joint,
                Class::Keyword => match self.word() {
                    b"as" => Mould::As,
                    b"lazy" | b"exception" => Mould::Joint,
                    b"true" | b"false" => Mould::Constant,
                    _ => break,
                },
                Class::Open(bracket) => {
                    self.bump();
                    out.push(Bit { mould: Mould::Inner(self.inner_pattern(bracket)), line });
                    continue;
                }
                _ => break,
            };
            self.bump();
            out.push(Bit { mould, line });
        }
        out
    }

    /// What stands in brackets, past the bracket that opens them.
    fn inner_pattern(&mut self, bracket: Bracket) -> Pattern {
        if self.depth >= MAX_DEPTH {
            self.close(bracket);
            return Pattern::default();
        }
        if self.class() == Some(Class::Extension) {
            self.close(bracket);
            return Pattern { line: self.line, ..Pattern::default() };
        }
        self.depth += 1;
        let made = if bracket == Bracket::Group {
            self.pattern_group()
        } else {
            let mut out = Pattern::default();
            loop {
                let mut part = self.pattern();
                self.annotation();
                if self.accept_operator(b"=") {
                    // `{ size = x }` binds `x`.
                    part = self.pattern();
                }
                out.bind(part.names);
                if !self.accept(Class::Semicolon) {
                    break;
                }
            }
            self.close(bracket);
            out
        };
        self.depth -= 1;
        made
    }

    /// `(x : t)`, `(x = value)`, `(type a)`, `(module M : S)`, `()`
    fn pattern_group(&mut self) -> Pattern {
        let line = self.here();
        if self.accept(Class::Close(Bracket::Group)) {
            return Pattern { unit: true, line, ..Pattern::default() };
        }
        if matches!(self.word(), b"type" | b"module") {
            // A type takes no value.
            let unit = self.word() == b"type";
            self.close(Bracket::Group);
            return Pattern { unit, line, ..Pattern::default() };
        }
        let mut made = self.pattern();
        self.annotation();
        if self.accept_operator(b"=") {
            made.default = Some(Box::new(self.sequence()));
        }
        self.close(Bracket::Group);
        made
    }

    // ---- values ----

    /// `a; b`, `let x = a in b`: up to what no line goes on with.
    fn sequence(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let mut out = Vec::new();
        loop {
            if self.word() == b"let" {
                let (item, goes_on) = self.local();
                out.push(item);
                if goes_on {
                    continue;
                }
            } else if self.starts() {
                out.push(self.expression());
            }
            if !self.accept(Class::Semicolon) {
                break;
            }
        }
        self.depth -= 1;
        block(out, line)
    }

    /// True if a value can start with the next token.
    fn starts(&self) -> bool {
        match self.class() {
            Some(Class::Keyword) => matches!(
                self.word(),
                b"let" | b"if" | b"match" | b"try" | b"fun" | b"function" | b"while" | b"for" | b"begin" | b"object" | b"new" | b"lazy"
                    | b"assert" | b"true" | b"false"
            ),
            Some(Class::Close(_) | Class::Semicolon | Class::Stop | Class::Colon | Class::Coerce | Class::Arrow | Class::Bar) | None => false,
            _ => true,
        }
    }

    /// `let ... in`, and whether an `in` came after it.
    fn local(&mut self) -> (Expr, bool) {
        let line = self.here();
        self.bump();
        let made = match self.word() {
            b"open" => Some(self.opened()),
            b"module" => self.module(line),
            b"exception" | b"type" | b"external" | b"class" => self.item(),
            _ => {
                self.accept_word(b"rec");
                let mut list = Vec::new();
                let mut start = line;
                loop {
                    let bits = self.bits();
                    self.annotation();
                    let value = self.accept_operator(b"=").then(|| self.sequence());
                    list.push(binding(bits, value, start, self.line));
                    start = self.here();
                    if !self.accept_word(b"and") {
                        break;
                    }
                }
                Some(Expr::new(Node::Let(list), line, self.line))
            }
        };
        (made.unwrap_or_else(|| Expr::nothing(line, self.line)), self.accept_word(b"in"))
    }

    /// A value up to a `;`.
    fn expression(&mut self) -> Expr {
        let line = self.here();
        let parts = self.parts();
        chain(parts, line)
    }

    fn parts(&mut self) -> Vec<Part> {
        let mut out: Vec<Part> = Vec::new();
        // The last piece is a value: another one needs an operator before it.
        let mut value = false;
        while let Some(class) = self.class() {
            let line = self.here();
            if let Some(name) = self.operator_name() {
                out.push(Part { piece: Piece::Word(name), line, end: self.line });
                value = true;
                continue;
            }
            let piece = match class {
                Class::Name => Piece::Word(self.string()),
                Class::Upper => Piece::Upper(self.string()),
                Class::Dot => Piece::Dot,
                Class::Hash => Piece::Hash,
                Class::Mark => Piece::Mark,
                Class::Label | Class::OptLabel => Piece::Label(label_name(self.text())),
                Class::Prefix => Piece::Sign,
                Class::Comma => Piece::Operator(",".into()),
                Class::Operator if self.text().starts_with(b"#") => Piece::Hash,
                Class::Operator => Piece::Operator(self.string()),
                Class::Any | Class::Tag | Class::Number | Class::Text | Class::Char | Class::Broken | Class::TypeVar => {
                    Piece::Value(Expr::nothing(line, line))
                }
                Class::Keyword => match self.word() {
                    word if is_word_operator(word) => Piece::Operator(self.string()),
                    b"true" | b"false" => Piece::Value(Expr::nothing(line, line)),
                    b"lazy" | b"assert" if !value => Piece::Sign,
                    b"new" if !value => Piece::New,
                    b"begin" | b"object" => {
                        let made = self.held(line);
                        out.push(Part { piece: Piece::Value(made), line, end: self.line });
                        value = true;
                        continue;
                    }
                    _ if value || !self.starts() => break,
                    _ => {
                        let made = self.held(line);
                        out.push(Part { piece: Piece::Value(made), line, end: self.line });
                        break;
                    }
                },
                Class::Open(bracket) => {
                    self.bump();
                    let made = self.brackets(bracket, line);
                    out.push(Part { piece: Piece::Value(made), line, end: self.line });
                    value = true;
                    continue;
                }
                _ => break,
            };
            value = !matches!(piece, Piece::Operator(_) | Piece::Sign);
            self.bump();
            out.push(Part { piece, line, end: self.line });
        }
        out
    }

    /// What stands in brackets, past the bracket that opens them.
    fn brackets(&mut self, bracket: Bracket, line: u32) -> Expr {
        if self.depth >= MAX_DEPTH {
            self.close(bracket);
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let made = match bracket {
            Bracket::Group if self.class() == Some(Class::Close(bracket)) => Expr::new(Node::Unit, line, self.here()),
            Bracket::Group if self.word() == b"module" => {
                self.bump();
                let shape = self.shape();
                packed(shape, line, self.line)
            }
            Bracket::Group => {
                let value = self.sequence();
                self.annotation();
                value
            }
            Bracket::Record => {
                let mut out = Vec::new();
                loop {
                    let start = self.here();
                    let parts = self.parts();
                    self.annotation();
                    let value = if self.is_operator(b"=") {
                        self.bump();
                        self.expression()
                    } else {
                        field(parts, start)
                    };
                    out.push(value);
                    // `{ r with x = 1 }`
                    if !self.accept_word(b"with") && !self.accept(Class::Semicolon) {
                        break;
                    }
                }
                group(out, line)
            }
            _ if self.accept(Class::Extension) => self.payload(line),
            _ => list(self.sequence()),
        };
        self.close(bracket);
        self.depth -= 1;
        made
    }

    /// The code of `[%name code]`. A type and a pattern say nothing.
    fn payload(&mut self, line: u32) -> Expr {
        let mut items = Vec::new();
        if self.class() != Some(Class::Colon) && self.text() != b"?" {
            self.items(&mut items);
        }
        block(items, line)
    }

    /// The value that starts with a keyword.
    fn held(&mut self, line: u32) -> Expr {
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let word = self.word();
        if word != b"let" {
            self.bump();
        }
        let node = match word {
            b"let" => {
                let made = self.sequence();
                self.depth -= 1;
                return made;
            }
            b"begin" if self.accept_word(b"end") => Node::Unit,
            b"begin" => {
                let made = self.sequence();
                self.accept_word(b"end");
                self.depth -= 1;
                return made;
            }
            b"if" => {
                let test = self.sequence();
                self.accept_word(b"then");
                let then = self.expression();
                let other = self.accept_word(b"else").then(|| Box::new(self.expression()));
                Node::If(Box::new(test), Box::new(then), other)
            }
            b"match" | b"try" => {
                let value = Box::new(self.sequence());
                self.accept_word(b"with");
                let arms = self.arms();
                if word == b"match" { Node::Match(value, arms) } else { Node::Try(value, arms) }
            }
            b"function" => Node::Function(self.arms()),
            b"fun" => {
                let bits = self.bits();
                if self.accept(Class::Colon) {
                    while self.class() != Some(Class::Arrow) && self.type_piece() {}
                }
                self.accept(Class::Arrow);
                Node::Fun(params(bits), Box::new(self.sequence()))
            }
            b"while" => {
                let test = Box::new(self.sequence());
                self.accept_word(b"do");
                let body = Box::new(self.sequence());
                self.accept_word(b"done");
                Node::While(test, body)
            }
            b"for" => {
                let name = self.pattern();
                self.accept_operator(b"=");
                let from = self.sequence();
                if self.word() == b"to" || self.word() == b"downto" {
                    self.bump();
                }
                let to = self.sequence();
                self.accept_word(b"do");
                let body = Box::new(self.sequence());
                self.accept_word(b"done");
                Node::For(name, Box::new(group(vec![from, to], line)), body)
            }
            b"object" => {
                let (own, items) = self.object();
                Node::Object(own, items)
            }
            _ => Node::Constant,
        };
        self.depth -= 1;
        Expr::new(node, line, self.line)
    }

    /// `| A x when test -> value | B -> value`
    fn arms(&mut self) -> Vec<Arm> {
        let mut out = Vec::new();
        self.accept(Class::Bar);
        loop {
            let pattern = self.pattern();
            let test = self.accept_word(b"when").then(|| self.sequence());
            if !self.accept(Class::Arrow) {
                break;
            }
            out.push(Arm { pattern, test, value: self.sequence() });
            if !self.accept(Class::Bar) {
                break;
            }
        }
        out
    }
}
