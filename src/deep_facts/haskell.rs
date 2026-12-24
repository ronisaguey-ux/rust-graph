//! Haskell off the CST: the tree `src/parser/haskell.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/haskell_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::haskell_record::Writer;
use crate::parser::haskell_tree::{Arm, Clause, Expr, Imported, Node, Piece};

impl Walker<'_> {
    pub(crate) fn run_haskell(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let file = self.stack[0].node;
            let mut items = self.hs_lines(file, 0);
            // `module A where { ... }`
            let headers = self.children(file).into_iter().filter(|part| self.kind(*part) == "module_header");
            let bodies: Vec<u32> = headers.flat_map(|header| self.hs_find(&self.children(header), "declarations")).collect();
            bodies.into_iter().for_each(|body| items.append(&mut self.hs_lines(body, 0)));
            Writer::write(self, &items);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The lines of a block, without what separates or encloses them.
    fn hs_lines(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.children(id).into_iter().filter(|part| self.hs_is_shape(*part)).map(|part| self.hs_declaration(part, depth)).collect()
    }

    /// True for all but single tokens.
    fn hs_is_shape(&self, id: u32) -> bool {
        !self.children(id).is_empty()
    }

    fn hs_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().copied().find(|part| self.kind(*part) == kind)
    }

    /// The lines after the `where` among `parts`.
    fn hs_inner(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let clause = self.hs_find(parts, "where_clause").map_or_else(Vec::new, |clause| self.children(clause));
        self.hs_find(&clause, "declarations").map_or_else(Vec::new, |lines| self.hs_lines(lines, depth))
    }

    fn hs_declaration(&self, id: u32, depth: u32) -> Expr {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let depth = depth + 1;
        // The keyword `type` is of the same kind as what follows it.
        let mut kinds = parts.iter().copied().filter(|part| self.kind(*part) == "type" && self.hs_is_shape(*part));
        let mut kind = || kinds.next().map_or_else(|| Expr::nothing(line, line), |kind| self.hs_expression(kind, depth));
        let node = match self.kind(id) {
            "module_header" => Node::Module(self.hs_find(&parts, "group").map(|names| Box::new(self.hs_value(names, depth)))),
            "import_declaration" => self.hs_imported(&parts, depth),
            "data_declaration" | "newtype_declaration" => {
                let made = parts.iter().filter(|part| self.kind(**part) == "data_constructor");
                let made: Vec<Expr> = made.map(|part| self.hs_expression(*part, depth)).collect();
                return Expr::data(&kind(), &made, &self.hs_inner(&parts, depth), line, end);
            }
            "type_declaration" => {
                let head = kind();
                // `type A = B` is a name for what is there.
                let makes = self.hs_find(&parts, "data").is_some();
                let made: Vec<Expr> = kinds.filter(|_| makes).map(|part| self.hs_expression(part, depth)).collect();
                return Expr::data(&head, &made, &self.hs_inner(&parts, depth), line, end);
            }
            "class_declaration" => return Expr::class(&kind(), self.hs_inner(&parts, depth), line, end),
            "instance_declaration" => return Expr::instance(&kind(), self.hs_inner(&parts, depth), line, end),
            "foreign_declaration" => {
                let names = parts.iter().filter(|part| self.kind(**part) == "variable");
                return Expr::foreign(names.map(|part| Expr::name(self.text(*part), self.line(*part))).collect(), line, end);
            }
            "pattern_declaration" => {
                let head = self.hs_find(&parts, "expression").map(|head| self.hs_expression(head, depth));
                let matches = self.hs_find(&parts, "matched").is_some();
                let arms = self.hs_arms(&parts, depth);
                Node::Synonym(Box::new(Clause { head, arms, inner: self.hs_inner(&parts, depth) }), matches)
            }
            "equation" => {
                let heads = parts.iter().filter(|part| self.kind(**part) == "expression");
                let heads = heads.map(|part| self.hs_expression(*part, depth)).collect();
                let typed = self.hs_find(&parts, "type_annotation").is_some();
                let clause = Clause { head: None, arms: self.hs_arms(&parts, depth), inner: self.hs_inner(&parts, depth) };
                return Expr::equation(heads, typed, clause, line, end);
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn hs_imported(&self, parts: &[u32], depth: u32) -> Node {
        let mut import = Imported::default();
        for part in parts.iter().copied() {
            match self.kind(part) {
                "qualified" => import.qualified = true,
                "hiding" => import.hiding = true,
                "constructor" => {
                    let name = String::from_utf8_lossy(self.text(part)).into_owned();
                    match import.module.is_empty() {
                        true => import.module = name,
                        false => import.alias = Some(name),
                    }
                }
                "group" => import.names = Some(self.hs_value(part, depth)),
                _ => {}
            }
        }
        Node::Import(Box::new(import))
    }

    /// The right sides among `parts`, with their guards.
    fn hs_arms(&self, parts: &[u32], depth: u32) -> Vec<Arm> {
        let mut arms = Vec::new();
        for part in parts.iter().copied() {
            let inner = self.children(part);
            let value = inner.iter().rev().find(|part| self.kind(**part) == "expression");
            let value = value.map_or_else(|| Expr::nothing(self.line(part), self.line(part)), |value| self.hs_expression(*value, depth));
            match self.kind(part) {
                "assigned" | "matched" | "reached" => arms.push(Arm { tests: Vec::new(), value }),
                "guarded" => {
                    let tests = inner.iter().filter(|part| self.kind(**part) == "statement");
                    arms.push(Arm { tests: tests.map(|test| self.hs_statement(*test, depth)).collect(), value });
                }
                _ => {}
            }
        }
        arms
    }

    fn hs_statement(&self, id: u32, depth: u32) -> Expr {
        let parts = self.children(id);
        let line = self.line(id);
        let left = self.hs_find(&parts, "expression").map_or_else(|| Expr::nothing(line, line), |left| self.hs_expression(left, depth));
        let right = self.hs_find(&parts, "matched").and_then(|_| self.hs_arms(&parts, depth).pop());
        Expr::statement(left, right.map(|right| right.value))
    }

    /// The parts of the kind `wanted` in the block among `parts`.
    fn hs_block(&self, parts: &[u32], block: &str, wanted: &str) -> Vec<u32> {
        let mut inner = self.hs_find(parts, block).map_or_else(Vec::new, |block| self.children(block));
        inner.retain(|part| self.kind(*part) == wanted);
        inner
    }

    fn hs_alternatives(&self, parts: &[u32], depth: u32) -> Vec<Clause> {
        let clause = |part: u32| {
            let parts = self.children(part);
            let head = self.hs_find(&parts, "expression").map(|head| self.hs_expression(head, depth));
            Clause { head, arms: self.hs_arms(&parts, depth), inner: self.hs_inner(&parts, depth) }
        };
        self.hs_block(parts, "alternatives", "alternative").into_iter().map(clause).collect()
    }

    /// An `expression`, a `type` or what a constructor is made from.
    fn hs_expression(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let piece = |part: u32| match self.kind(part) {
            "record" => Piece::Fields(Node::fields(self.hs_items(part, depth + 1))),
            "prefix_operator" => Piece::Other,
            "@" => Piece::As,
            "type_at" => Piece::TypeAt,
            _ => Piece::Value(self.hs_value(part, depth + 1)),
        };
        Expr::chain(self.children(id).into_iter().map(piece).collect(), line, end)
    }

    fn hs_value(&self, id: u32, depth: u32) -> Expr {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        let nothing = || Expr::nothing(line, line);
        let values: Vec<u32> = parts.iter().copied().filter(|part| self.kind(*part) == "expression").collect();
        let value = |at: usize| values.get(at).map_or_else(nothing, |value| self.hs_expression(*value, depth));
        let node = match self.kind(id) {
            "variable" | "constructor" => return Expr::name(self.text(id), line),
            "operator" => return Expr::operator(self.text(id), line),
            mark @ ("->" | "=>" | "::" | "forall") => return Expr::operator(mark.as_bytes(), line),
            kind @ ("group" | "list" | "quote") => Node::group(self.hs_items(id, depth), kind == "list"),
            "lambda_expression" if self.hs_find(&parts, "cases").is_some() => Node::Cases(self.hs_alternatives(&parts, depth)),
            "lambda_expression" | "arrow_procedure" => {
                let arrow = self.hs_find(&parts, "->").map_or(0, |arrow| self.nodes[arrow as usize].start);
                let given = values.first().is_some_and(|first| self.nodes[*first as usize].start < arrow);
                let params = if given { value(0) } else { nothing() };
                Node::Lambda(Box::new(params), Box::new(value(usize::from(given))))
            }
            "let_expression" => {
                let items = self.hs_find(&parts, "declarations").map_or_else(Vec::new, |lines| self.hs_lines(lines, depth));
                Node::Let(items, self.hs_find(&parts, "in").map(|_| Box::new(value(0))))
            }
            "if_expression" if self.hs_find(&parts, "guards").is_some() => {
                Node::If(self.hs_arms(&self.hs_block(&parts, "guards", "guarded"), depth))
            }
            "if_expression" => {
                let first = Arm { tests: vec![value(0)], value: value(1) };
                let other = (values.len() > 2).then(|| Arm { tests: Vec::new(), value: value(2) });
                Node::If([first].into_iter().chain(other).collect())
            }
            "case_expression" => Node::Case(Box::new(value(0)), self.hs_alternatives(&parts, depth)),
            "do_expression" => {
                let lines = self.hs_block(&parts, "statements", "statement");
                Node::Do(lines.into_iter().map(|line| self.hs_statement(line, depth)).collect())
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// What stands in a bracket.
    fn hs_items(&self, id: u32, depth: u32) -> Vec<Piece> {
        let mut pieces = Vec::new();
        for part in self.children(id) {
            pieces.push(match self.kind(part) {
                "expression" => Piece::Value(self.hs_expression(part, depth)),
                "declarations" => {
                    pieces.extend(self.hs_lines(part, depth).into_iter().map(Piece::Value));
                    continue;
                }
                ".." => Piece::Value(Expr::new(Node::All, self.line(part), self.line(part))),
                "," => Piece::Comma,
                "|" => Piece::Bar,
                "->" => Piece::Arrow,
                "<-" => Piece::LeftArrow,
                "module" => Piece::Shown,
                _ => Piece::Other,
            });
        }
        pieces
    }
}
