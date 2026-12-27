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
        let (mut cutter, mut toks) = (Cutter::default(), Vec::new());
        let (mut start, mut line) = (0, 1);
        while start < self.src.len() {
            let (class, end) = cutter.next(self.src, start);
            if !matches!(class, Class::Blank | Class::Comment | Class::Attribute) {
                toks.push(Token { class, start, end, line });
            }
            line += self.src[start..end].iter().filter(|byte| **byte == b'\n').count() as u32;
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

    fn bump(&mut self) {
        if let Some(token) = self.toks.get(self.at) {
            self.line = token.line + self.src[token.start..token.end].iter().filter(|byte| **byte == b'\n').count() as u32;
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
                &text[..text.iter().position(|byte| !byte.is_ascii_lowercase()).unwrap_or(text.len())]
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

