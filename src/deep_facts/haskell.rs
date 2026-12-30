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
            for header in self.hs_children(file).filter(|part| self.kind(*part) == "module_header") {
                if let Some(body) = self.hs_find(header, "declarations") {
                    items.append(&mut self.hs_lines(body, 0));
                }
            }
            Writer::write(self, &items);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn hs_children(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let mut child = self.node(id).first_child;
        std::iter::from_fn(move || {
            if child == NONE {
                None
            } else {
                let current = child;
                child = self.node(current).next_sibling;
                Some(current)
            }
        })
    }

    /// The lines of a block, without what separates or encloses them.
    fn hs_lines(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.hs_children(id).filter(|part| self.hs_is_shape(*part)).map(|part| self.hs_declaration(part, depth)).collect()
    }

    /// True for all but single tokens.
    #[inline]
    fn hs_is_shape(&self, id: u32) -> bool {
        self.node(id).first_child != NONE
    }

    #[inline]
    fn hs_find(&self, id: u32, kind: &str) -> Option<u32> {
        self.hs_children(id).find(|part| self.kind(*part) == kind)
    }

    #[inline]
    fn hs_nth_expr(&self, id: u32, nth: usize) -> Option<u32> {
        self.hs_children(id).filter(|part| self.kind(*part) == "expression").nth(nth)
    }

    /// The lines after the `where` among children of `id`.
    fn hs_inner(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.hs_find(id, "where_clause")
            .and_then(|clause| self.hs_find(clause, "declarations"))
            .map_or_else(Vec::new, |lines| self.hs_lines(lines, depth))
    }

    fn hs_declaration(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let depth = depth + 1;
        // The keyword `type` is of the same kind as what follows it.
        let mut kinds = self.hs_children(id).filter(|part| self.kind(*part) == "type" && self.hs_is_shape(*part));
        let mut kind = || kinds.next().map_or_else(|| Expr::nothing(line, line), |kind| self.hs_expression(kind, depth));
        let node = match self.kind(id) {
            "module_header" => Node::Module(self.hs_find(id, "group").map(|names| Box::new(self.hs_value(names, depth)))),
            "import_declaration" => self.hs_imported(id, depth),
            "data_declaration" | "newtype_declaration" => {
                let made: Vec<Expr> = self
                    .hs_children(id)
                    .filter(|part| self.kind(*part) == "data_constructor")
                    .map(|part| self.hs_expression(part, depth))
                    .collect();
                return Expr::data(&kind(), &made, &self.hs_inner(id, depth), line, end);
            }
            "type_declaration" => {
                let head = kind();
                // `type A = B` is a name for what is there.
                let makes = self.hs_find(id, "data").is_some();
                let made: Vec<Expr> = if makes {
                    kinds.map(|part| self.hs_expression(part, depth)).collect()
                } else {
                    Vec::new()
                };
                return Expr::data(&head, &made, &self.hs_inner(id, depth), line, end);
            }
            "class_declaration" => return Expr::class(&kind(), self.hs_inner(id, depth), line, end),
            "instance_declaration" => return Expr::instance(&kind(), self.hs_inner(id, depth), line, end),
            "foreign_declaration" => {
                let names = self
                    .hs_children(id)
                    .filter(|part| self.kind(*part) == "variable")
                    .map(|part| Expr::name(self.text(part), self.line(part)))
                    .collect();
                return Expr::foreign(names, line, end);
            }
            "pattern_declaration" => {
                let head = self.hs_find(id, "expression").map(|head| self.hs_expression(head, depth));
                let matches = self.hs_find(id, "matched").is_some();
                let arms = self.hs_arms(id, depth);
                Node::Synonym(Box::new(Clause { head, arms, inner: self.hs_inner(id, depth) }), matches)
            }
            "equation" => {
                let heads = self
                    .hs_children(id)
                    .filter(|part| self.kind(*part) == "expression")
                    .map(|part| self.hs_expression(part, depth))
                    .collect();
                let typed = self.hs_find(id, "type_annotation").is_some();
                let clause = Clause { head: None, arms: self.hs_arms(id, depth), inner: self.hs_inner(id, depth) };
                return Expr::equation(heads, typed, clause, line, end);
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn hs_imported(&self, id: u32, depth: u32) -> Node {
        let mut import = Imported::default();
        for part in self.hs_children(id) {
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
                "group" if import.names.is_none() => import.names = Some(self.hs_value(part, depth)),
                _ => {}
            }
        }
        Node::Import(Box::new(import))
    }

    /// The right sides among children of `id`, with their guards.
    fn hs_arms(&self, id: u32, depth: u32) -> Vec<Arm> {
        let mut arms = Vec::new();
        for part in self.hs_children(id) {
            let kind = self.kind(part);
            if !matches!(kind, "assigned" | "matched" | "reached" | "guarded") {
                continue;
            }
            let mut value_node = None;
            for child in self.hs_children(part) {
                if self.kind(child) == "expression" {
                    value_node = Some(child);
                }
            }
            let value = value_node
                .map_or_else(|| Expr::nothing(self.line(part), self.line(part)), |value| self.hs_expression(value, depth));
            match kind {
                "assigned" | "matched" | "reached" => arms.push(Arm { tests: Vec::new(), value }),
                "guarded" => {
                    let tests = self
                        .hs_children(part)
                        .filter(|child| self.kind(*child) == "statement")
                        .map(|test| self.hs_statement(test, depth))
                        .collect();
                    arms.push(Arm { tests, value });
                }
                _ => {}
            }
        }
        arms
    }

    fn hs_statement(&self, id: u32, depth: u32) -> Expr {
        let line = self.line(id);
        let left = self.hs_find(id, "expression").map_or_else(|| Expr::nothing(line, line), |left| self.hs_expression(left, depth));
        let right = self.hs_find(id, "matched").and_then(|_| self.hs_arms(id, depth).pop());
        Expr::statement(left, right.map(|right| right.value))
    }

    fn hs_alternatives(&self, id: u32, depth: u32) -> Vec<Clause> {
        let Some(block) = self.hs_find(id, "alternatives") else {
            return Vec::new();
        };
        self.hs_children(block)
            .filter(|part| self.kind(*part) == "alternative")
            .map(|part| {
                let head = self.hs_find(part, "expression").map(|head| self.hs_expression(head, depth));
                Clause { head, arms: self.hs_arms(part, depth), inner: self.hs_inner(part, depth) }
            })
            .collect()
    }

    /// An `expression`, a `type` or what a constructor is made from.
    fn hs_expression(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let next = depth + 1;
        let pieces = self
            .hs_children(id)
            .map(|part| match self.kind(part) {
                "record" => Piece::Fields(Node::fields(self.hs_items(part, next))),
                "prefix_operator" => Piece::Other,
                "@" => Piece::As,
                "type_at" => Piece::TypeAt,
                _ => Piece::Value(self.hs_value(part, next)),
            })
            .collect();
        Expr::chain(pieces, line, end)
    }

    fn hs_value(&self, id: u32, depth: u32) -> Expr {
        let kind = self.kind(id);
        let line = self.line(id);
        match kind {
            "variable" | "constructor" => return Expr::name(self.text(id), line),
            "operator" => return Expr::operator(self.text(id), line),
            "->" | "=>" | "::" | "forall" => return Expr::operator(kind.as_bytes(), line),
            "group" | "list" | "quote" => {
                return Expr::new(Node::group(self.hs_items(id, depth), kind == "list"), line, self.end_line(id));
            }
            "lambda_expression" | "arrow_procedure" | "let_expression" | "if_expression" | "case_expression" | "do_expression" => {}
            _ => return Expr::new(Node::Constant, line, self.end_line(id)),
        }
        let end = self.end_line(id);
        let nothing = || Expr::nothing(line, line);
        let value = |at: usize| self.hs_nth_expr(id, at).map_or_else(nothing, |value| self.hs_expression(value, depth));
        let node = match kind {
            "lambda_expression" if self.hs_find(id, "cases").is_some() => Node::Cases(self.hs_alternatives(id, depth)),
            "lambda_expression" | "arrow_procedure" => {
                let arrow = self.hs_find(id, "->").map_or(0, |arrow| self.nodes[arrow as usize].start);
                let first = self.hs_nth_expr(id, 0);
                let given = first.is_some_and(|first| self.nodes[first as usize].start < arrow);
                let params = if given { self.hs_expression(first.unwrap(), depth) } else { nothing() };
                Node::Lambda(Box::new(params), Box::new(value(usize::from(given))))
            }
            "let_expression" => {
                let items = self.hs_find(id, "declarations").map_or_else(Vec::new, |lines| self.hs_lines(lines, depth));
                Node::Let(items, self.hs_find(id, "in").map(|_| Box::new(value(0))))
            }
            "if_expression" => {
                if let Some(guards) = self.hs_find(id, "guards") {
                    Node::If(self.hs_arms(guards, depth))
                } else {
                    let mut exprs = self.hs_children(id).filter(|part| self.kind(*part) == "expression");
                    let cond = exprs.next().map_or_else(nothing, |v| self.hs_expression(v, depth));
                    let then_br = exprs.next().map_or_else(nothing, |v| self.hs_expression(v, depth));
                    let else_br = exprs.next().map(|v| Arm { tests: Vec::new(), value: self.hs_expression(v, depth) });
                    let first = Arm { tests: vec![cond], value: then_br };
                    let mut arms = Vec::with_capacity(1 + usize::from(else_br.is_some()));
                    arms.push(first);
                    if let Some(other) = else_br {
                        arms.push(other);
                    }
                    Node::If(arms)
                }
            }
            "case_expression" => Node::Case(Box::new(value(0)), self.hs_alternatives(id, depth)),
            "do_expression" => {
                let lines = self
                    .hs_find(id, "statements")
                    .map(|block| {
                        self.hs_children(block)
                            .filter(|part| self.kind(*part) == "statement")
                            .map(|line| self.hs_statement(line, depth))
                            .collect()
                    })
                    .unwrap_or_default();
                Node::Do(lines)
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// What stands in a bracket.
    fn hs_items(&self, id: u32, depth: u32) -> Vec<Piece> {
        let mut pieces = Vec::new();
        for part in self.hs_children(id) {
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
