//! Elm off the CST: the tree `src/parser/elm.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/haskell_record.rs`, for both readers.

use super::*;
use crate::parser::elm_tree::{alternative, branches, equation, expression, group, import, module, record, Item, Piece};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::haskell_record::Writer;
use crate::parser::haskell_tree::{Clause, Expr, Node};

impl Walker<'_> {
    pub(crate) fn run_elm(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.elm_lines(self.stack[0].node, 0);
            Writer::write(self, &items);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The lines of a block, without what separates or encloses them.
    fn elm_lines(&self, id: u32, depth: u32) -> Vec<Expr> {
        let lines = self.children(id).into_iter().filter(|part| self.node(*part).first_child != NONE);
        lines.map(|part| self.elm_declaration(part, depth)).collect()
    }

    fn elm_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().copied().find(|part| self.kind(*part) == kind)
    }

    /// The first expression among `parts`.
    fn elm_value(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.elm_find(parts, "expression").map(|value| self.elm_expression(value, depth))
    }

    /// The bracket after the `exposing` among `parts`.
    fn elm_exposing(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        let exposing = self.elm_find(parts, "exposing")?;
        self.child_of_kind(exposing, "group").map(|names| self.elm_bracket(names, depth))
    }

    fn elm_declaration(&self, id: u32, depth: u32) -> Expr {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        let assigned = || {
            let node = self.elm_find(&parts, "assigned")?;
            self.child_of_kind(node, "expression").map(|value| self.elm_expression(value, depth))
        };
        let node = match self.kind(id) {
            "module_header" => module(self.elm_exposing(&parts, depth)),
            "import_declaration" => {
                let names = parts.iter().filter(|part| self.kind(**part) == "constructor");
                let mut names = names.map(|part| String::from_utf8_lossy(self.text(*part)).into_owned());
                let of = names.next().unwrap_or_default();
                import(of, names.next(), self.elm_exposing(&parts, depth))
            }
            "type_declaration" => {
                let types = parts.iter().filter(|part| self.kind(**part) == "type_expression");
                let mut types = types.map(|part| self.elm_expression(*part, depth));
                let head = types.next().unwrap_or_else(|| Expr::nothing(line, line));
                // `type alias A = B` is a name for what is there.
                let made: Vec<Expr> = if self.elm_find(&parts, "alias").is_some() { Vec::new() } else { types.collect() };
                return Expr::data(&head, &made, &[], line, end);
            }
            "port_declaration" => return Expr::foreign(self.elm_value(&parts, depth).into_iter().collect(), line, end),
            "infix_declaration" => {
                let head = self.elm_find(&parts, "group").map(|head| self.elm_bracket(head, depth));
                return equation(head, false, assigned(), line, end);
            }
            "equation" => {
                let typed = self.elm_find(&parts, "type_annotation").is_some();
                return equation(self.elm_value(&parts, depth), typed, assigned(), line, end);
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// An `expression` or a `type_expression`.
    fn elm_expression(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let pieces = self.children(id).into_iter().map(|part| self.elm_piece(part, depth + 1)).collect();
        expression(pieces, line, end)
    }

    fn elm_piece(&self, id: u32, depth: u32) -> Piece {
        let (parts, line) = (self.children(id), self.line(id));
        let values = parts.iter().filter(|part| self.kind(**part) == "expression");
        let mut values = values.map(|part| self.elm_expression(*part, depth));
        let mut value = || Box::new(values.next().unwrap_or_else(|| Expr::nothing(line, line)));
        let node = match self.kind(id) {
            "variable" | "constructor" => return Piece::Value(Expr::name(self.text(id), line)),
            "operator" => return Piece::Value(Expr::operator(self.text(id), line)),
            "group" | "list" | "record" => return Piece::Value(self.elm_bracket(id, depth)),
            "minus" | "->" => return Piece::Other,
            "field" => return Piece::Field,
            "alias_pattern" => {
                let name = self.elm_find(&parts, "variable");
                return name.map_or(Piece::Other, |name| Piece::As(Expr::name(self.text(name), self.line(name))));
            }
            "lambda_expression" => Node::Lambda(value(), value()),
            "let_expression" => {
                let items = self.elm_find(&parts, "declarations").map_or_else(Vec::new, |lines| self.elm_lines(lines, depth));
                Node::Let(items, Some(value()))
            }
            "if_expression" => {
                let mut arms = Vec::new();
                for _ in parts.iter().filter(|part| self.kind(**part) == "then") {
                    arms.extend(values.next().zip(values.next()));
                }
                branches(arms, values.next())
            }
            "case_expression" => {
                let lines = self.elm_find(&parts, "alternatives").map_or_else(Vec::new, |lines| self.children(lines));
                let lines = lines.into_iter().filter(|line| self.kind(*line) == "alternative");
                Node::Case(value(), lines.map(|line| self.elm_alternative(line, depth)).collect())
            }
            _ => Node::Constant,
        };
        Piece::Value(Expr::new(node, line, self.end_line(id)))
    }

    fn elm_alternative(&self, id: u32, depth: u32) -> Clause {
        let parts = self.children(id).into_iter().filter(|part| self.kind(*part) == "expression");
        let mut values = parts.map(|part| self.elm_expression(part, depth));
        let head = values.next().unwrap_or_else(|| Expr::nothing(self.line(id), self.line(id)));
        alternative(head, values.next())
    }

    /// `(...)`, `[...]`, `{...}`
    fn elm_bracket(&self, id: u32, depth: u32) -> Expr {
        let line = self.line(id);
        let item = |part: u32| match self.kind(part) {
            "expression" => Item::Value(self.elm_expression(part, depth)),
            "," => Item::Comma,
            "|" => Item::Bar,
            ".." => Item::All(self.line(part)),
            _ => Item::Other,
        };
        let items = self.children(id).into_iter().map(item).collect();
        let node = if self.kind(id) == "record" { record(items, line) } else { group(items) };
        Expr::new(node, line, self.end_line(id))
    }
}
