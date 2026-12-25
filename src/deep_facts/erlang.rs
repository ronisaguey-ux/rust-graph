//! Erlang off the CST: the tree `src/parser/erlang.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/erlang_record.rs`, for both readers.

use super::*;
use crate::parser::erlang_record::Writer;
use crate::parser::erlang_tree::{unquoted, Clause, Expr, Node, Piece, Try};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_erlang(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let forms: Vec<Expr> = self.children(self.stack[0].node).iter().map(|form| self.erl_form(*form)).collect();
            Writer::write(self, &forms);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn erl_form(&self, id: u32) -> Expr {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        match (self.kind(id), parts.split_first()) {
            ("attribute", Some((name, rest))) => Expr::attribute(self.text(*name), self.erl_pieces(rest, 0), line, end),
            ("function_definition", _) => Expr::new(Node::Function(self.erl_clauses(&parts, 0)), line, end),
            _ => Expr::nothing(line, end),
        }
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a list may be put together from any number of parts.
    fn erl_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "generator" | "pair" | "annotated" | "binary" | "match_expression" | "remote" | "call" | "updated" | "adjacent"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.erl_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.erl_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn erl_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let Some(last) = rest.last().copied() else { return left };
        match self.kind(id) {
            "remote" if rest.len() > 1 => Expr::remote(left, self.erl_operand(last, depth)),
            "call" => Expr::call(left, self.erl_pieces(&self.children(last), depth), self.end_line(id)),
            "updated" => {
                let line = left.line;
                self.erl_record(Some(left), last, line, depth)
            }
            "adjacent" => Expr::infix(b"", left, self.erl_operand(last, depth)),
            _ if rest.len() > 1 => Expr::infix(self.text(rest[0]), left, self.erl_nested(last, depth)),
            _ => left,
        }
    }

    fn erl_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.erl_expression(id, depth + 1)
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn erl_is_value(&self, id: u32) -> bool {
        self.node(id).first_child != NONE || matches!(self.kind(id), "atom" | "variable" | "constant" | "string")
    }

    fn erl_pieces(&self, parts: &[u32], depth: u32) -> Vec<Piece> {
        let mut out = Vec::with_capacity(parts.len());
        for &part in parts {
            let kind = self.kind(part);
            if matches!(kind, "(" | ")" | "[" | "]" | "{" | "}" | "<<" | ">>" | ".") {
                continue;
            }
            out.push(if self.node(part).first_child != NONE || matches!(kind, "atom" | "variable" | "constant" | "string") {
                Piece::Value(self.erl_nested(part, depth))
            } else {
                match kind {
                    "," => Piece::Comma,
                    "||" => Piece::Bars,
                    _ => Piece::Other,
                }
            });
        }
        out
    }

    fn erl_values(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.erl_is_value(**part)).map(|part| self.erl_nested(*part, depth)).collect()
    }

    fn erl_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().copied().find(|part| self.kind(*part) == kind)
    }

    /// The expressions that are direct parts of a shape, as its body.
    fn erl_body(&self, parts: &[u32], line: u32, depth: u32) -> Expr {
        let end = parts.last().map_or(line, |last| self.end_line(*last));
        Expr::new(Node::Body(self.erl_values(parts, depth)), line, end)
    }

    fn erl_clauses(&self, parts: &[u32], depth: u32) -> Vec<Clause> {
        let clauses = parts.iter().filter(|part| matches!(self.kind(**part), "clause" | "function_clause" | "test_clause" | "timeout"));
        clauses.map(|clause| self.erl_clause(*clause, depth)).collect()
    }

    fn erl_clause(&self, id: u32, depth: u32) -> Clause {
        let parts = self.children(id);
        let arrow = parts.iter().position(|part| self.kind(*part) == "->");
        let (before, after) = parts.split_at(arrow.unwrap_or(parts.len()));
        let body = after.first().map(|arrow| self.erl_body(after, self.line(*arrow), depth));
        if matches!(self.kind(id), "test_clause" | "timeout") {
            return Clause { head: None, tests: self.erl_values(before, depth), body };
        }
        let guard = self.erl_find(before, "guard");
        let head = before.first().filter(|head| Some(**head) != guard).map(|head| self.erl_nested(*head, depth));
        let tests = guard.map_or_else(Vec::new, |guard| self.erl_values(&self.children(guard), depth));
        Clause { head, tests, body }
    }

    /// `#name{...}`, `#name.field`
    fn erl_record(&self, base: Option<Expr>, id: u32, line: u32, depth: u32) -> Expr {
        let parts = self.children(id);
        let fields = self.erl_find(&parts, "tuple").map(|fields| self.erl_pieces(&self.children(fields), depth));
        let dot = parts.iter().position(|part| self.kind(*part) == "field_dot");
        let field = dot.and_then(|dot| parts.get(dot + 1)).map(|field| unquoted(self.text(*field)));
        Expr::record(base, fields, field, line, self.end_line(id))
    }

    fn erl_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let clauses = |kind: &str| self.erl_find(&parts, kind).map_or_else(Vec::new, |found| self.erl_clauses(&self.children(found), depth));
        let node = match self.kind(id) {
            "atom" => Node::atom(self.text(id)),
            "variable" => Node::variable(self.text(id)),
            "constant" => Node::constant(self.text(id)),
            "string" => Node::text(self.text(id)),
            "macro_use" => {
                let Some(name) = parts.first() else { return Expr::nothing(line, end) };
                let name = Expr::new(Node::of_macro(self.text(*name)), line, self.end_line(*name));
                return match parts.get(1) {
                    Some(follower) if depth < MAX_DEPTH => Expr::after_macro(name, self.erl_operand(*follower, depth + 1)),
                    _ => name,
                };
            }
            "unary" => match parts.last() {
                Some(inner) if parts.len() > 1 => return Expr::prefixed(self.erl_nested(*inner, depth), line),
                _ => Node::Constant,
            },
            "record" => return self.erl_record(None, id, line, depth),
            "parenthesized_expression" | "list" | "tuple" | "binary_literal" => {
                Node::bracket(parts.first().map_or(b"", |open| self.text(*open)), self.erl_pieces(&parts, depth))
            }
            "fun_reference" if parts.len() > 1 => return Expr::refer(self.erl_nested(parts[1], depth), line, end),
            "catch_expression" if parts.len() > 1 => self.erl_nested(parts[1], depth).node,
            "fun_expression" => Node::Fun(self.erl_clauses(&parts, depth)),
            "begin_expression" => self.erl_body(&parts, line, depth).node,
            "case_expression" if parts.len() > 1 => {
                Node::Case(Box::new(self.erl_nested(parts[1], depth)), self.erl_clauses(&parts[2..], depth))
            }
            "if_expression" | "receive_expression" => {
                Node::Case(Box::new(Expr::nothing(line, line)), self.erl_clauses(&parts, depth))
            }
            "try_expression" | "maybe_expression" => {
                let inner = ["clause", "handlers", "cleanup", "otherwise"];
                let body: Vec<u32> = parts.iter().copied().filter(|part| !inner.contains(&self.kind(*part))).collect();
                let last = self.erl_find(&parts, "cleanup");
                Node::Try(Box::new(Try {
                    body: self.erl_body(&body, line, depth),
                    arms: self.erl_clauses(&parts, depth),
                    handlers: clauses(if self.kind(id) == "try_expression" { "handlers" } else { "otherwise" }),
                    last: last.map(|last| self.erl_body(&self.children(last), self.line(last), depth)),
                }))
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }
}
