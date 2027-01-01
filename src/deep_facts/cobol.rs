//! COBOL off the CST: the tree `src/parser/cobol.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/cobol_tree.rs`, and what it records in
//! `src/parser/cobol_record.rs`, for both readers.

use super::*;
use crate::deep::batch_f::cobol::take_joined_for;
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
            // Reuse the continued-token map built during lexing when available.
            let joined = take_joined_for(self.src).unwrap_or_else(|| joined(self.src));
            let reader = Reader { walker: self, joined };
            for id in reader.child_iter(self.stack[0].node) {
                reader.item(id, &mut items);
            }
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
        Writer::write(self, items.finish(line));
    }
}

struct ChildIter<'w, 'a> {
    walker: &'w Walker<'a>,
    next: u32,
}

impl Iterator for ChildIter<'_, '_> {
    type Item = u32;

    #[inline]
    fn next(&mut self) -> Option<u32> {
        let id = self.next;
        if id == NONE {
            return None;
        }
        self.next = self.walker.node(id).next_sibling;
        Some(id)
    }
}

struct Reader<'w, 'a> {
    walker: &'w Walker<'a>,
    joined: BTreeMap<usize, Vec<u8>>,
}

impl<'w, 'a> Reader<'w, 'a> {
    #[inline]
    fn kind(&self, id: u32) -> &str {
        self.walker.kind(id)
    }

    #[inline]
    fn child_iter(&self, id: u32) -> ChildIter<'w, 'a> {
        ChildIter { walker: self.walker, next: self.walker.node(id).first_child }
    }

    #[inline]
    fn text(&self, id: u32) -> &[u8] {
        if self.joined.is_empty() {
            return self.walker.text(id);
        }
        let start = self.walker.node(id).start as usize;
        self.joined.get(&start).map_or_else(|| self.walker.text(id), Vec::as_slice)
    }

    #[inline]
    fn line(&self, id: u32) -> u32 {
        self.walker.line(id)
    }

    #[inline]
    fn at(&self, id: u32) -> At {
        At { line: self.line(id), end: self.walker.end_line(id) }
    }

    fn item(&self, id: u32, items: &mut Items) {
        let at = self.at(id);
        let kind = self.kind(id);
        if matches!(kind, "ERROR" | ".") {
            items.other(Vec::new(), at);
            return;
        }
        let mut iter = self.child_iter(id);
        let first_id = iter.next();
        let first = first_id.map_or(&b""[..], |first| self.text(first));
        match kind {
            "section_header" => items.section(name(first), self.parts_iter(iter, 0), at),
            "paragraph_header" => items.paragraph(name(first), at),
            "program_id" => items.program(self.parts_iter(iter, 0), at),
            "end_marker" => items.end(self.parts_iter(iter, 0), at),
            "division_header" => items.division(&word(first), self.parts_iter(iter, 0), at),
            "data_description" => items.data(level(first), self.parts_iter(iter, 0), at),
            "entry" => items.entry(&word(first), self.parts_iter(iter, 0), at),
            "heading" => items.heading(&word(first), self.parts_iter(iter, 0), at),
            _ => items.push(self.statement(id, 0)),
        }
    }

    /// The operands among `ids`.
    fn parts_iter(&self, ids: impl Iterator<Item = u32>, depth: u32) -> Vec<Part> {
        ids.filter_map(|id| self.part(id, depth)).collect()
    }

    fn part(&self, id: u32, depth: u32) -> Option<Part> {
        let At { line, end } = self.at(id);
        let part = match self.kind(id) {
            "reference" => {
                let mut names = Vec::new();
                let mut groups = Vec::new();
                for child in self.child_iter(id) {
                    match self.kind(child) {
                        "name" => names.push(name(self.text(child))),
                        "qualifier" => {
                            if let Some(last) = self.child_iter(child).last() {
                                names.push(name(self.text(last)));
                            }
                        }
                        "group" => groups.push(self.group(child, depth)),
                        _ => {}
                    }
                }
                Part::Value(reference(&names, groups, line, end))
            }
            "function_call" => {
                let mut iter = self.child_iter(id);
                let called = iter.next().map_or_else(String::new, |first| name(self.text(first)));
                let groups = iter.filter(|child| self.kind(*child) == "group").map(|child| self.group(child, depth)).collect();
                Part::Value(function(called, groups, line, end))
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

    fn group(&self, id: u32, depth: u32) -> Vec<Part> {
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        self.parts_iter(self.child_iter(id), depth + 1)
    }

    fn copy(&self, id: u32) -> Expr {
        let mut iter = self.child_iter(id);
        let copies = iter.next().is_some_and(|first| self.text(first).eq_ignore_ascii_case(b"COPY"));
        let text = iter.next().filter(|_| copies).map_or(&b""[..], |second| match self.kind(second) {
            "reference" => self.child_iter(second).next().map_or(&b""[..], |name| self.text(name)),
            "string" => self.text(second),
            _ => b"",
        });
        self.at(id).copied(text)
    }

    #[inline]
    fn is_statement(&self, id: u32) -> bool {
        self.kind(id).ends_with("_statement")
    }

    /// The statements among `ids`.
    fn statements_iter(&self, ids: impl Iterator<Item = u32>, depth: u32) -> Vec<Expr> {
        ids.filter(|id| self.is_statement(*id)).map(|id| self.statement(id, depth)).collect()
    }

    /// The operands `ids` start with, and the statements after them. A `COPY`
    /// before the first statement is an operand.
    fn split_iter(&self, ids: impl Iterator<Item = u32>, depth: u32) -> (Vec<Part>, Vec<Expr>) {
        let mut parts = Vec::new();
        let mut stmts = Vec::new();
        let mut in_stmts = false;
        for id in ids {
            if !in_stmts && self.is_statement(id) && self.kind(id) != "copy_statement" {
                in_stmts = true;
            }
            if in_stmts {
                if self.is_statement(id) {
                    stmts.push(self.statement(id, depth));
                }
            } else if let Some(part) = self.part(id, depth) {
                parts.push(part);
            }
        }
        (parts, stmts)
    }

    fn statement(&self, id: u32, depth: u32) -> Expr {
        let at = self.at(id);
        let mut iter = self.child_iter(id);
        let Some(first) = iter.next().filter(|_| depth < MAX_DEPTH) else { return Expr::nothing(at.line, at.end) };
        let depth = depth + 1;
        match self.kind(id) {
            "if_statement" => {
                let mut test = Vec::new();
                let mut then_stmts = Vec::new();
                let mut other = None;
                for child in iter {
                    match self.kind(child) {
                        "condition" => test = self.parts_iter(self.child_iter(child), depth),
                        "else_clause" => other = Some(at.body(self.statements_iter(self.child_iter(child), depth))),
                        _ if self.is_statement(child) => then_stmts.push(self.statement(child, depth)),
                        _ => {}
                    }
                }
                at.chosen(test, at.body(then_stmts), other)
            }
            "evaluate_statement" | "search_statement" => {
                let mut parts = Vec::new();
                let mut whens = Vec::new();
                let mut phrases = Vec::new();
                for child in iter {
                    match self.kind(child) {
                        "when_clause" => {
                            let (wparts, items) = self.split_iter(self.child_iter(child), depth);
                            whens.push((self.at(child), wparts, items));
                        }
                        "phrase" => {
                            let (pparts, items) = self.split_iter(self.child_iter(child), depth);
                            phrases.push(self.at(child).phrase(pparts, items));
                        }
                        _ => {
                            if let Some(p) = self.part(child, depth) {
                                parts.push(p);
                            }
                        }
                    }
                }
                at.selected(parts, whens, phrases)
            }
            "perform_loop_statement" => {
                let (parts, items) = self.split_iter(iter, depth);
                at.looped(parts, at.body(items))
            }
            "perform_statement" => at.performed(self.parts_iter(iter, depth)),
            "exec_statement" => at.executed(self.parts_iter(iter, depth)),
            "copy_statement" => self.copy(id),
            _ => {
                let mut parts = Vec::new();
                let mut phrases = Vec::new();
                for child in iter {
                    if self.kind(child) == "phrase" {
                        let (pparts, items) = self.split_iter(self.child_iter(child), depth);
                        phrases.push(self.at(child).phrase(pparts, items));
                    } else if let Some(p) = self.part(child, depth) {
                        parts.push(p);
                    }
                }
                at.statement(&word(self.text(first)), parts, phrases)
            }
        }
    }
}
