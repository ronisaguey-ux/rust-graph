//! PowerShell from tokens: statements, pipelines and expressions.
//!
//! `powershell_tokens` has decided what every token is where it stands, so
//! nothing here looks ahead. What the tree means is in `powershell_record.rs`;
//! `src/deep_facts/powershell.rs` builds the same tree off the CST.

use super::d_tree::{Expr, Node};
use super::fortran::MAX_DEPTH;
use super::powershell_record::Writer;
use super::powershell_tree::{
    attribute, chained, class, data, declared, grouped, left, method, params, piped, routine, switched, text, tried, using, variable, walked, word,
    Command, Fold, Mixed,
};
use super::Parser;
use crate::lexer::powershell_tokens::{cut, Bracket, Class, Token};

struct Reader<'a> {
    src: &'a [u8],
    toks: Vec<(Token, u32)>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_powershell(&mut self) {
        let (mut toks, mut line) = (Vec::new(), 1);
        for token in cut(self.src) {
            if !matches!(token.class, Class::Blank | Class::Comment) {
                toks.push((token, line));
            }
            line += self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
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
        self.toks.get(self.at).map(|(token, _)| token.class)
    }

    fn text(&self) -> &'a [u8] {
        self.toks.get(self.at).map_or(b"", |(token, _)| &self.src[token.start..token.end])
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |(_, line)| *line)
    }

    fn bump(&mut self) -> &'a [u8] {
        let text = self.text();
        if let Some((_, line)) = self.toks.get(self.at) {
            self.line = line + text.iter().filter(|byte| **byte == b'\n').count() as u32;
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

    fn opens(&self, bracket: Bracket) -> bool {
        self.class() == Some(Class::Open(bracket))
    }

    fn accept_word(&mut self, word: &[u8]) -> bool {
        self.class() == Some(Class::Keyword) && self.text().eq_ignore_ascii_case(word) && self.accept(Class::Keyword)
    }

    /// The statements up to the end of the block, which is left standing.
    fn lines(&mut self) -> Vec<Expr> {
        let mut items = Vec::new();
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let at = self.at;
            if self.opens(Bracket::Mark) {
                items.extend(self.attribute());
            } else if !self.accept(Class::End) && !self.accept(Class::Label) {
                items.push(self.statement());
            }
            if self.at == at {
                self.bump();
            }
        }
        items
    }

    /// The statements in the bracket that opens here, if it does.
    fn inside(&mut self, bracket: Bracket) -> Vec<Expr> {
        if !self.accept(Class::Open(bracket)) {
            return Vec::new();
        }
        let items = self.lines();
        self.accept(Class::Close(bracket));
        items
    }

    fn block(&mut self) -> Expr {
        let line = self.here();
        let items = self.inside(Bracket::Block);
        Expr::body(items, line, self.line)
    }

    /// `(a)`, `$(a)`, `@(a)`
    fn group(&mut self, bracket: Bracket) -> Expr {
        let line = self.here();
        let items = self.inside(bracket);
        grouped(items, line, self.line)
    }

    fn attribute(&mut self) -> Option<Expr> {
        let line = self.here();
        self.accept(Class::Open(Bracket::Mark));
        self.accept(Class::Name);
        let args = self.given(Bracket::Call);
        self.accept(Class::Close(Bracket::Mark));
        attribute(args, line, self.line)
    }

    /// The values between commas in the bracket that opens here.
    fn given(&mut self, bracket: Bracket) -> Vec<Expr> {
        let mut items = Vec::new();
        if !self.accept(Class::Open(bracket)) {
            return items;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            let at = self.at;
            if !self.accept(Class::Separator) {
                let item = self.expression();
                items.push(if self.accept(Class::Assign) { self.expression() } else { item });
            }
            if self.at == at {
                self.bump();
            }
        }
        self.accept(Class::Close(bracket));
        items
    }

    fn statement(&mut self) -> Expr {
        let line = self.here();
        if self.depth >= MAX_DEPTH {
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let found = if self.class() == Some(Class::Keyword) { self.keyword(line) } else { self.pipeline() };
        self.depth -= 1;
        found
    }

    /// The value after `return`, if there is one.
    fn rest(&mut self) -> Option<Expr> {
        (!matches!(self.class(), None | Some(Class::End | Class::Close(_)))).then(|| self.statement())
    }

    fn keyword(&mut self, line: u32) -> Expr {
        let word = self.bump().to_ascii_lowercase();
        match &word[..] {
            b"if" => {
                let mut arms = vec![(Some(self.group(Bracket::Paren)), self.block())];
                while self.accept_word(b"elseif") {
                    arms.push((Some(self.group(Bracket::Paren)), self.block()));
                }
                if self.accept_word(b"else") {
                    arms.push((None, self.block()));
                }
                Expr::new(Node::Branch(arms), line, self.line)
            }
            b"while" => {
                let test = self.group(Bracket::Paren);
                let body = self.block();
                Expr::new(Node::While(Box::new(test), Box::new(body)), line, self.line)
            }
            b"do" => {
                let body = self.block();
                let tested = self.accept_word(b"while") || self.accept_word(b"until");
                let test = tested.then(|| self.group(Bracket::Paren));
                Expr::new(Expr::repeated(body, test, line), line, self.line)
            }
            b"for" => {
                let mut head = vec![Vec::new()];
                self.accept(Class::Open(Bracket::Paren));
                while !matches!(self.class(), None | Some(Class::Close(_))) {
                    let at = self.at;
                    if self.accept(Class::End) {
                        head.push(Vec::new());
                    } else if let Some(part) = head.last_mut() {
                        part.push(self.statement());
                    }
                    if self.at == at {
                        self.bump();
                    }
                }
                self.accept(Class::Close(Bracket::Paren));
                let body = self.block();
                Expr::new(Expr::counted(head, body, line), line, self.line)
            }
            b"foreach" => {
                while matches!(self.class(), Some(class) if class != Class::Open(Bracket::Each) && class != Class::Open(Bracket::Block)) {
                    self.bump();
                }
                self.accept(Class::Open(Bracket::Each));
                let target = self.expression();
                self.accept_word(b"in");
                let list = self.rest().unwrap_or_else(|| Expr::nothing(line, line));
                self.accept(Class::Close(Bracket::Each));
                let body = self.block();
                walked(target, list, body, line)
            }
            b"switch" => self.switch(line),
            b"try" => {
                let body = self.block();
                let mut handlers = Vec::new();
                while self.accept_word(b"catch") {
                    handlers.push(self.handler());
                }
                let last = self.accept_word(b"finally").then(|| self.block());
                tried(body, handlers, last, line, self.line)
            }
            b"trap" => {
                let handler = self.handler();
                tried(Expr::nothing(line, line), vec![handler], None, line, self.line)
            }
            b"class" | b"enum" => self.titled(line),
            b"param" => {
                let items = self.parameters();
                params(items, line, self.line)
            }
            b"begin" | b"process" | b"end" | b"clean" | b"dynamicparam" => self.block(),
            b"data" => {
                let name = (self.class() == Some(Class::Word)).then(|| self.bump());
                while matches!(self.class(), Some(Class::Word | Class::Parameter | Class::Comma)) {
                    self.bump();
                }
                let body = self.block();
                data(name, body)
            }
            b"using" => {
                let mut words = Vec::new();
                while !matches!(self.class(), None | Some(Class::End | Class::Close(_))) {
                    let at = self.at;
                    words.push(self.argument());
                    if self.at == at {
                        self.bump();
                    }
                }
                using(&words, line, self.line)
            }
            b"return" => {
                let value = self.rest().map(Box::new);
                Expr::new(Node::Return(value), line, self.line)
            }
            b"throw" | b"exit" => {
                let value = self.rest();
                left(value, line, self.line)
            }
            b"break" | b"continue" => {
                if !matches!(self.class(), None | Some(Class::End | Class::Close(_))) {
                    self.argument();
                }
                Expr::nothing(line, self.line)
            }
            // `function`, `filter`, `workflow`, `configuration`
            _ if self.class() == Some(Class::Name) => {
                let name = self.bump();
                let items = self.parameters();
                let body = self.inside(Bracket::Block);
                routine(Some(name), items, body, line, self.line)
            }
            _ => Expr::nothing(line, self.line),
        }
    }

    /// `[A], [B] { ... }` after `catch`
    fn handler(&mut self) -> Expr {
        while matches!(self.class(), Some(Class::Type | Class::Comma)) {
            self.bump();
        }
        self.block()
    }

    fn switch(&mut self, line: u32) -> Expr {
        let (mut of, mut arms) = (Vec::new(), Vec::new());
        while !matches!(self.class(), None | Some(Class::Open(Bracket::Switch) | Class::Close(_) | Class::End)) {
            let at = self.at;
            if !self.accept(Class::Parameter) {
                of.push(self.argument());
            }
            if self.at == at {
                self.bump();
            }
        }
        if self.accept(Class::Open(Bracket::Switch)) {
            while !matches!(self.class(), None | Some(Class::Close(_))) {
                let at = self.at;
                if !self.accept(Class::End) {
                    let test = self.argument();
                    arms.push((test, self.block()));
                }
                if self.at == at {
                    self.bump();
                }
            }
            self.accept(Class::Close(Bracket::Switch));
        }
        switched(of, arms, line, self.line)
    }

    /// `([A]$a = b, $c)`
    fn parameters(&mut self) -> Vec<Expr> {
        let (mut items, mut of) = (Vec::new(), None);
        if !self.accept(Class::Open(Bracket::Params)) {
            return items;
        }
        while !matches!(self.class(), None | Some(Class::Close(_))) {
            match self.class() {
                Some(Class::Open(Bracket::Mark)) => items.extend(self.attribute()),
                Some(Class::Type) => {
                    of = Some(self.bump());
                }
                Some(Class::Variable) => {
                    let (line, name) = (self.here(), self.bump());
                    let value = self.accept(Class::Assign).then(|| self.expression());
                    items.push(declared(of.take(), name, value, line));
                }
                _ => {
                    of = None;
                    self.bump();
                }
            }
        }
        self.accept(Class::Close(Bracket::Params));
        items
    }

    /// `name : bases { ... }` after `class` or `enum`
    fn titled(&mut self, line: u32) -> Expr {
        let name = self.bump();
        let mut bases = Vec::new();
        while matches!(self.class(), Some(Class::Colon | Class::Separator | Class::Name)) {
            if self.class() == Some(Class::Name) {
                bases.push((self.text(), self.here()));
            }
            self.bump();
        }
        let (mut body, mut of) = (Vec::new(), None);
        if self.accept(Class::Open(Bracket::Block)) {
            while !matches!(self.class(), None | Some(Class::Close(_))) {
                body.extend(self.member(&mut of));
            }
            self.accept(Class::Close(Bracket::Block));
        }
        class(name, &bases, body, line, self.line)
    }

    /// One part of a class. `of` is the type that is written before it.
    fn member(&mut self, of: &mut Option<&'a [u8]>) -> Option<Expr> {
        let line = self.here();
        if self.opens(Bracket::Mark) {
            return self.attribute();
        }
        let is_name = self.class() == Some(Class::Name);
        if !is_name && self.class() != Some(Class::Variable) {
            match self.class() {
                Some(Class::Type) => *of = Some(self.text()),
                Some(Class::Modifier) => {}
                _ => *of = None,
            }
            self.bump();
            return None;
        }
        let of = of.take();
        let name = self.bump();
        if is_name && self.opens(Bracket::Params) {
            let items = self.parameters();
