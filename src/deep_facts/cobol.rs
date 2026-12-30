//! COBOL off the CST: the tree `src/parser/cobol.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/cobol_tree.rs`, and what it records in
//! `src/parser/cobol_record.rs`, for both readers.

use super::*;
use crate::lexer::cobol_tokens::joined;
use crate::parser::cobol_record::Writer;
use crate::parser::cobol_tree::{function, level, literal, name, reference, word, At, Items, Part};
use crate::parser::d_tree::Expr;
use crate::parser::fortran::MAX_DEPTH;
use std::collections::BTreeMap;

impl Walker<'_> {
    pub(crate) fn run_cobol(&mut self) {
        let line = self.line_starts.len() as u32;
        let mut items = Items::default();
        if !self.nodes.is_empty() {
            // Only a word that goes on in the next line says more than its bytes.
            let joined = joined(self.src);
            let reader = Reader { walker: self, joined };
            for id in reader.children(self.stack[0].node) {
                reader.item(id, &mut items);
            }
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
        Writer::write(self, items.finish(line));
    }
}

struct Reader<'w, 'a> {
    walker: &'w Walker<'a>,
    joined: BTreeMap<usize, Vec<u8>>,
}

impl Reader<'_, '_> {
    fn kind(&self, id: u32) -> &str {
        self.walker.kind(id)
    }

    fn children(&self, id: u32) -> Vec<u32> {
        self.walker.children(id)
    }

    fn text(&self, id: u32) -> &[u8] {
        let start = self.walker.node(id).start as usize;
        self.joined.get(&start).map_or_else(|| self.walker.text(id), Vec::as_slice)
    }

    fn line(&self, id: u32) -> u32 {
        self.walker.line(id)
    }

    fn at(&self, id: u32) -> At {
        At { line: self.line(id), end: self.walker.end_line(id) }
    }

    fn item(&self, id: u32, items: &mut Items) {
        let at = self.at(id);
        let children = self.children(id);
        let first = children.first().map_or(&b""[..], |first| self.text(*first));
        let rest = children.get(1..).unwrap_or_default();
        match self.kind(id) {
            "section_header" => items.section(name(first), self.parts(rest, 0), at),
            "paragraph_header" => items.paragraph(name(first), at),
            "program_id" => items.program(self.parts(rest, 0), at),
            "end_marker" => items.end(self.parts(rest, 0), at),
            "division_header" => items.division(&word(first), self.parts(rest, 0), at),
            "data_description" => items.data(level(first), self.parts(rest, 0), at),
            "entry" => items.entry(&word(first), self.parts(rest, 0), at),
            "heading" => items.heading(&word(first), self.parts(rest, 0), at),
            "ERROR" | "." => items.other(Vec::new(), at),
            _ => items.push(self.statement(id, 0)),
        }
    }

    /// The operands among `ids`.
    fn parts(&self, ids: &[u32], depth: u32) -> Vec<Part> {
        ids.iter().filter_map(|id| self.part(*id, depth)).collect()
    }

    fn part(&self, id: u32, depth: u32) -> Option<Part> {
        let At { line, end } = self.at(id);
        let part = match self.kind(id) {
            "reference" => {
                let children = self.children(id);
                let mut names = Vec::new();
                for child in &children {
                    match self.kind(*child) {
                        "name" => names.push(name(self.text(*child))),
                        "qualifier" => names.extend(self.children(*child).last().map(|last| name(self.text(*last)))),
                        _ => {}
                    }
                }
                Part::Value(reference(&names, self.groups(&children, depth), line, end))
            }
            "function_call" => {
                let children = self.children(id);
                let called = children.first().map_or_else(String::new, |first| name(self.text(*first)));
                Part::Value(function(called, self.groups(&children, depth), line, end))
            }
            "group" => Part::Group(self.group(id, depth), line, end),
            "word" => Part::Word(word(self.text(id))),
            "operator" => Part::Mark(word(self.text(id))),
            "constant" => Part::Value(Expr::nothing(line, end)),
            "string" | "bad_string" => Part::Value(Expr::new(literal(self.text(id)), line, end)),
            "copy_statement" => Part::Copy(self.copy(id)),
            _ => return None,
        };
        Some(part)
    }

    fn groups(&self, ids: &[u32], depth: u32) -> Vec<Vec<Part>> {
        ids.iter().filter(|id| self.kind(**id) == "group").map(|id| self.group(*id, depth)).collect()
    }

    fn group(&self, id: u32, depth: u32) -> Vec<Part> {
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        self.parts(&self.children(id), depth + 1)
    }

    fn copy(&self, id: u32) -> Expr {
        let children = self.children(id);
        let copies = children.first().is_some_and(|first| word(self.text(*first)) == "COPY");
        let text = children.get(1).filter(|_| copies).map_or(&b""[..], |second| match self.kind(*second) {
            "reference" => self.children(*second).first().map_or(&b""[..], |name| self.text(*name)),
            "string" => self.text(*second),
            _ => b"",
        });
        self.at(id).copied(text)
    }

    fn is_statement(&self, id: u32) -> bool {
        self.kind(id).ends_with("_statement")
    }

    /// The statements among `ids`.
    fn statements(&self, ids: &[u32], depth: u32) -> Vec<Expr> {
        ids.iter().filter(|id| self.is_statement(**id)).map(|id| self.statement(*id, depth)).collect()
    }

    /// The operands `ids` start with, and the statements after them. A `COPY`
    /// before the first statement is an operand.
    fn split(&self, ids: &[u32], depth: u32) -> (Vec<Part>, Vec<Expr>) {
        let is_first = |id: &u32| self.is_statement(*id) && self.kind(*id) != "copy_statement";
        let (parts, rest) = ids.split_at(ids.iter().position(is_first).unwrap_or(ids.len()));
        (self.parts(parts, depth), self.statements(rest, depth))
    }

    /// `AT END ... NOT AT END ...`
    fn phrases(&self, ids: &[u32], depth: u32) -> Vec<Expr> {
        let phrases = ids.iter().filter(|id| self.kind(**id) == "phrase");
        let read = phrases.map(|id| {
            let (parts, items) = self.split(&self.children(*id), depth);
            self.at(*id).phrase(parts, items)
        });
        read.collect()
    }

    fn statement(&self, id: u32, depth: u32) -> Expr {
        let at = self.at(id);
        let children = self.children(id);
        let Some((first, rest)) = children.split_first().filter(|_| depth < MAX_DEPTH) else { return Expr::nothing(at.line, at.end) };
        let depth = depth + 1;
        match self.kind(id) {
            "if_statement" => {
                let of_kind = |kind| rest.iter().find(|id| self.kind(**id) == kind).map(|id| self.children(*id));
                let test = of_kind("condition").map_or_else(Vec::new, |test| self.parts(&test, depth));
                let other = of_kind("else_clause").map(|other| at.body(self.statements(&other, depth)));
                at.chosen(test, at.body(self.statements(rest, depth)), other)
            }
            "evaluate_statement" | "search_statement" => {
                let whens = rest.iter().filter(|id| self.kind(**id) == "when_clause").map(|when| {
                    let (parts, items) = self.split(&self.children(*when), depth);
                    (self.at(*when), parts, items)
                });
                at.selected(self.parts(rest, depth), whens.collect(), self.phrases(rest, depth))
            }
            "perform_loop_statement" => {
                let (parts, items) = self.split(rest, depth);
                at.looped(parts, at.body(items))
            }
            "perform_statement" => at.performed(self.parts(rest, depth)),
            "exec_statement" => at.executed(self.parts(rest, depth)),
            "copy_statement" => self.copy(id),
            _ => at.statement(&word(self.text(*first)), self.parts(rest, depth), self.phrases(rest, depth)),
        }
    }
}
