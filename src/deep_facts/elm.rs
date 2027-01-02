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
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.node(child).first_child != NONE {
                out.push(self.elm_declaration(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    /// The first expression child of `id`.
    fn elm_value(&self, id: u32, depth: u32) -> Option<Expr> {
        self.child_of_kind(id, "expression").map(|value| self.elm_expression(value, depth))
    }

    /// The bracket after the `exposing` child of `id`.
    fn elm_exposing(&self, id: u32, depth: u32) -> Option<Expr> {
        let exposing = self.child_of_kind(id, "exposing")?;
        self.child_of_kind(exposing, "group").map(|names| self.elm_bracket(names, depth))
    }

    /// The expression inside the `assigned` child of `id`.
    fn elm_assigned(&self, id: u32, depth: u32) -> Option<Expr> {
        let assigned = self.child_of_kind(id, "assigned")?;
        self.child_of_kind(assigned, "expression").map(|value| self.elm_expression(value, depth))
    }

    fn elm_declaration(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let node = match self.kind(id) {
            "module_header" => module(self.elm_exposing(id, depth)),
            "import_declaration" => {
                let mut of = String::new();
                let mut alias = None;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if self.kind(child) == "constructor" {
                        let text = String::from_utf8_lossy(self.text(child)).into_owned();
                        if of.is_empty() {
                            of = text;
                        } else if alias.is_none() {
                            alias = Some(text);
                            break;
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                import(of, alias, self.elm_exposing(id, depth))
            }
            "type_declaration" => {
                let alias = self.child_of_kind(id, "alias").is_some();
                let mut head = None;
                let mut made = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if self.kind(child) == "type_expression" {
                        if head.is_none() {
                            head = Some(self.elm_expression(child, depth));
                            if alias {
                                break;
                            }
                        } else {
                            made.push(self.elm_expression(child, depth));
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                let head = head.unwrap_or_else(|| Expr::nothing(line, line));
                // `type alias A = B` is a name for what is there.
                return Expr::data(&head, &made, &[], line, end);
            }
            "port_declaration" => return Expr::foreign(self.elm_value(id, depth).into_iter().collect(), line, end),
            "infix_declaration" => {
                let head = self.child_of_kind(id, "group").map(|head| self.elm_bracket(head, depth));
                return equation(head, false, self.elm_assigned(id, depth), line, end);
            }
            "equation" => {
                let typed = self.child_of_kind(id, "type_annotation").is_some();
                return equation(self.elm_value(id, depth), typed, self.elm_assigned(id, depth), line, end);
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
        let mut pieces = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            pieces.push(self.elm_piece(child, depth + 1));
            child = self.node(child).next_sibling;
        }
        expression(pieces, line, end)
    }

    fn elm_piece(&self, id: u32, depth: u32) -> Piece {
        let line = self.line(id);
        let node = match self.kind(id) {
            "variable" | "constructor" => return Piece::Value(Expr::name(self.text(id), line)),
            "operator" => return Piece::Value(Expr::operator(self.text(id), line)),
            "group" | "list" | "record" => return Piece::Value(self.elm_bracket(id, depth)),
            "minus" | "->" => return Piece::Other,
            "field" => return Piece::Field,
            "alias_pattern" => {
                let name = self.child_of_kind(id, "variable");
                return name.map_or(Piece::Other, |name| Piece::As(Expr::name(self.text(name), self.line(name))));
            }
            "lambda_expression" => {
                let mut first = None;
                let mut second = None;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if self.kind(child) == "expression" {
                        if first.is_none() {
                            first = Some(self.elm_expression(child, depth));
                        } else {
                            second = Some(self.elm_expression(child, depth));
                            break;
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                let params = Box::new(first.unwrap_or_else(|| Expr::nothing(line, line)));
                let body = Box::new(second.unwrap_or_else(|| Expr::nothing(line, line)));
                Node::Lambda(params, body)
            }
            "let_expression" => {
                let items = self.child_of_kind(id, "declarations").map_or_else(Vec::new, |lines| self.elm_lines(lines, depth));
                let body = Box::new(self.elm_value(id, depth).unwrap_or_else(|| Expr::nothing(line, line)));
                Node::Let(items, Some(body))
            }
            "if_expression" => {
                let mut thens = 0usize;
                let mut exprs = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    match self.kind(child) {
                        "then" => thens += 1,
                        "expression" => exprs.push(self.elm_expression(child, depth)),
                        _ => {}
                    }
                    child = self.node(child).next_sibling;
                }
                let mut values = exprs.into_iter();
                let mut arms = Vec::with_capacity(thens);
                for _ in 0..thens {
                    arms.extend(values.next().zip(values.next()));
                }
                branches(arms, values.next())
            }
            "case_expression" => {
                let of = Box::new(self.elm_value(id, depth).unwrap_or_else(|| Expr::nothing(line, line)));
                let mut alts = Vec::new();
                if let Some(lines) = self.child_of_kind(id, "alternatives") {
                    let mut child = self.node(lines).first_child;
                    while child != NONE {
                        if self.kind(child) == "alternative" {
                            alts.push(self.elm_alternative(child, depth));
                        }
                        child = self.node(child).next_sibling;
                    }
                }
                Node::Case(of, alts)
            }
            _ => Node::Constant,
        };
        Piece::Value(Expr::new(node, line, self.end_line(id)))
    }

    fn elm_alternative(&self, id: u32, depth: u32) -> Clause {
        let mut head = None;
        let mut body = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.kind(child) == "expression" {
                if head.is_none() {
                    head = Some(self.elm_expression(child, depth));
                } else {
                    body = Some(self.elm_expression(child, depth));
                    break;
                }
            }
            child = self.node(child).next_sibling;
        }
        let head = head.unwrap_or_else(|| Expr::nothing(self.line(id), self.line(id)));
        alternative(head, body)
    }

    /// `(...)`, `[...]`, `{...}`
    fn elm_bracket(&self, id: u32, depth: u32) -> Expr {
        let line = self.line(id);
        let mut items = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            items.push(match self.kind(child) {
                "expression" => Item::Value(self.elm_expression(child, depth)),
                "," => Item::Comma,
                "|" => Item::Bar,
                ".." => Item::All(self.line(child)),
                _ => Item::Other,
            });
            child = self.node(child).next_sibling;
        }
        let node = if self.kind(id) == "record" { record(items, line) } else { group(items) };
        Expr::new(node, line, self.end_line(id))
    }
}
