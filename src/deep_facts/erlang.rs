//! Erlang off the CST: the tree `src/parser/erlang.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/erlang_record.rs`, for both readers.

use super::*;
use crate::parser::erlang_record::Writer;
use crate::parser::erlang_tree::{unquoted, Clause, Expr, Node, Piece, Try};
use crate::parser::fortran::MAX_DEPTH;

impl<'a> Walker<'a> {
    pub(crate) fn run_erlang(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let mut writer = Writer::new();
            let mut child = self.node(self.stack[0].node).first_child;
            while child != NONE {
                let form = self.erl_form(child);
                writer.form(self, &form);
                child = self.node(child).next_sibling;
            }
            writer.finish(self);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn erl_span(&self, id: u32) -> (u32, u32) {
        let node = self.node(id);
        let line = self.line_of(node.start);
        let end_off = node.end.saturating_sub(1);
        let end = if end_off <= node.start || self.line_starts.get(line as usize).is_none_or(|&next| end_off < next) {
            line
        } else {
            self.line_of(end_off)
        };
        (line, end)
    }

    #[inline]
    fn erl_first(&self, id: u32) -> Option<u32> {
        let c = self.node(id).first_child;
        (c != NONE).then_some(c)
    }

    #[inline]
    fn erl_next(&self, id: u32) -> Option<u32> {
        let c = self.node(id).next_sibling;
        (c != NONE).then_some(c)
    }

    fn erl_last(&self, id: u32) -> Option<u32> {
        let mut child = self.node(id).first_child;
        let mut last = NONE;
        while child != NONE {
            last = child;
            child = self.node(child).next_sibling;
        }
        (last != NONE).then_some(last)
    }

    fn erl_form(&self, id: u32) -> Expr<'a> {
        let (line, end) = self.erl_span(id);
        match (self.kind(id), self.erl_first(id)) {
            ("attribute", Some(name)) => {
                let pieces = self.erl_pieces_from(self.node(name).next_sibling, 0);
                Expr::attribute(self.text(name), pieces, line, end)
            }
            ("function_definition", _) => Expr::new(Node::Function(self.erl_clauses_from(self.node(id).first_child, 0)), line, end),
            _ => Expr::nothing(line, end),
        }
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a list may be put together from any number of parts.
    fn erl_expression(&self, id: u32, depth: u32) -> Expr<'a> {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "generator" | "pair" | "annotated" | "binary" | "match_expression" | "remote" | "call" | "updated" | "adjacent"
        ) {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            chain.push(at);
            at = first;
        }
        let mut left = self.erl_operand(at, depth);
        for at in chain.into_iter().rev() {
            left = self.erl_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn erl_step(&self, left: Expr<'a>, id: u32, depth: u32) -> Expr<'a> {
        let first = self.node(id).first_child;
        let second = self.node(first).next_sibling;
        if second == NONE {
            return left;
        }
        let mut last = second;
        let mut has_third = false;
        let mut cur = self.node(second).next_sibling;
        while cur != NONE {
            has_third = true;
            last = cur;
            cur = self.node(cur).next_sibling;
        }
        match self.kind(id) {
            "remote" if has_third => Expr::remote(left, self.erl_operand(last, depth)),
            "call" => Expr::call(left, self.erl_pieces_from(self.node(last).first_child, depth), self.end_line(id)),
            "updated" => {
                let line = left.line;
                self.erl_record(Some(left), last, line, depth)
            }
            "adjacent" => Expr::infix(b"", left, self.erl_operand(last, depth)),
            _ if has_third => Expr::infix(self.text(second), left, self.erl_nested(last, depth)),
            _ => left,
        }
    }

    fn erl_nested(&self, id: u32, depth: u32) -> Expr<'a> {
        if depth >= MAX_DEPTH {
            let (line, end) = self.erl_span(id);
            return Expr::nothing(line, end);
        }
        self.erl_expression(id, depth + 1)
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn erl_is_value(&self, id: u32) -> bool {
        self.node(id).first_child != NONE || matches!(self.kind(id), "atom" | "variable" | "constant" | "string")
    }

    fn erl_pieces_from(&self, mut child: u32, depth: u32) -> Vec<Piece<'a>> {
        let mut out = Vec::new();
        while child != NONE {
            let kind = self.kind(child);
            if !matches!(kind, "(" | ")" | "[" | "]" | "{" | "}" | "<<" | ">>" | ".") {
                out.push(if self.node(child).first_child != NONE || matches!(kind, "atom" | "variable" | "constant" | "string") {
                    Piece::Value(self.erl_nested(child, depth))
                } else {
                    match kind {
                        "," => Piece::Comma,
                        "||" => Piece::Bars,
                        _ => Piece::Other,
                    }
                });
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    fn erl_values_range(&self, mut child: u32, stop: u32, depth: u32) -> Vec<Expr<'a>> {
        let mut out = Vec::new();
        while child != stop && child != NONE {
            if self.erl_is_value(child) {
                out.push(self.erl_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    /// The expressions that are direct parts of a shape, as its body.
    fn erl_body_from(&self, mut child: u32, line: u32, depth: u32) -> Expr<'a> {
        let mut values = Vec::new();
        let mut last = NONE;
        while child != NONE {
            last = child;
            if self.erl_is_value(child) {
                values.push(self.erl_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        let end = if last == NONE { line } else { self.end_line(last) };
        Expr::new(Node::Body(values), line, end)
    }

    fn erl_clauses_from(&self, mut child: u32, depth: u32) -> Vec<Clause<'a>> {
        let mut out = Vec::new();
        while child != NONE {
            if matches!(self.kind(child), "clause" | "function_clause" | "test_clause" | "timeout") {
                out.push(self.erl_clause(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    fn erl_clause(&self, id: u32, depth: u32) -> Clause<'a> {
        let first = self.node(id).first_child;
        let mut arrow = NONE;
        let mut guard = NONE;
        let mut cur = first;
        while cur != NONE {
            let k = self.kind(cur);
            if k == "->" {
                arrow = cur;
                break;
            }
            if guard == NONE && k == "guard" {
                guard = cur;
            }
            cur = self.node(cur).next_sibling;
        }
        let body = (arrow != NONE).then(|| self.erl_body_from(arrow, self.line(arrow), depth));
        if matches!(self.kind(id), "test_clause" | "timeout") {
            return Clause { head: None, tests: self.erl_values_range(first, arrow, depth), body };
        }
        let head = (first != NONE && first != arrow && first != guard).then(|| self.erl_nested(first, depth));
        let tests = if guard != NONE {
            self.erl_values_range(self.node(guard).first_child, NONE, depth)
        } else {
            Vec::new()
        };
        Clause { head, tests, body }
    }

    /// `#name{...}`, `#name.field`
    fn erl_record(&self, base: Option<Expr<'a>>, id: u32, line: u32, depth: u32) -> Expr<'a> {
        let mut fields = None;
        let mut field = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            match self.kind(child) {
                "tuple" if fields.is_none() => {
                    fields = Some(self.erl_pieces_from(self.node(child).first_child, depth));
                }
                "field_dot" if field.is_none() => {
                    let next = self.node(child).next_sibling;
                    if next != NONE {
                        field = Some(unquoted(self.text(next)));
                    }
                }
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
        Expr::record(base, fields, field, line, self.end_line(id))
    }

    fn erl_operand(&self, id: u32, depth: u32) -> Expr<'a> {
        let (line, end) = self.erl_span(id);
        let node = match self.kind(id) {
            "atom" => Node::atom(self.text(id)),
            "variable" => Node::variable(self.text(id)),
            "constant" => Node::constant(self.text(id)),
            "string" => Node::text(self.text(id)),
            "macro_use" => {
                let Some(name) = self.erl_first(id) else { return Expr::nothing(line, end) };
                let name_expr = Expr::new(Node::of_macro(self.text(name)), line, self.end_line(name));
                return match self.erl_next(name) {
                    Some(follower) if depth < MAX_DEPTH => Expr::after_macro(name_expr, self.erl_operand(follower, depth + 1)),
                    _ => name_expr,
                };
            }
            "unary" => {
                let first = self.erl_first(id);
                let last = self.erl_last(id);
                match (first, last) {
                    (Some(f), Some(l)) if f != l => return Expr::prefixed(self.erl_nested(l, depth), line),
                    _ => Node::Constant,
                }
            }
            "record" => return self.erl_record(None, id, line, depth),
            "parenthesized_expression" | "list" | "tuple" | "binary_literal" => {
                let first = self.node(id).first_child;
                let open = if first == NONE { b"".as_slice() } else { self.text(first) };
                Node::bracket(open, self.erl_pieces_from(first, depth))
            }
            "fun_reference" => match self.erl_first(id).and_then(|first| self.erl_next(first)) {
                Some(target) => return Expr::refer(self.erl_nested(target, depth), line, end),
                None => Node::Constant,
            },
            "catch_expression" => match self.erl_first(id).and_then(|first| self.erl_next(first)) {
                Some(target) => self.erl_nested(target, depth).node,
                None => Node::Constant,
            },
            "fun_expression" => Node::Fun(self.erl_clauses_from(self.node(id).first_child, depth)),
            "begin_expression" => self.erl_body_from(self.node(id).first_child, line, depth).node,
            "case_expression" => match self.erl_first(id).and_then(|first| self.erl_next(first)) {
                Some(of) => Node::Case(
                    Box::new(self.erl_nested(of, depth)),
                    self.erl_clauses_from(self.node(of).next_sibling, depth),
                ),
                None => Node::Constant,
            },
            "if_expression" | "receive_expression" => {
                Node::Case(Box::new(Expr::nothing(line, line)), self.erl_clauses_from(self.node(id).first_child, depth))
            }
            "try_expression" | "maybe_expression" => {
                let handler_kind = if self.kind(id) == "try_expression" { "handlers" } else { "otherwise" };
                let mut body_vals = Vec::new();
                let mut body_last = NONE;
                let mut arms = Vec::new();
                let mut handlers = Vec::new();
                let mut cleanup = NONE;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    let k = self.kind(child);
                    if matches!(k, "clause" | "function_clause" | "test_clause" | "timeout") {
                        arms.push(self.erl_clause(child, depth));
                    } else if k == handler_kind {
                        handlers = self.erl_clauses_from(self.node(child).first_child, depth);
                    } else if k == "cleanup" {
                        cleanup = child;
                    } else if !matches!(k, "handlers" | "otherwise") {
                        body_last = child;
                        if self.erl_is_value(child) {
                            body_vals.push(self.erl_nested(child, depth));
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                let body_end = if body_last == NONE { line } else { self.end_line(body_last) };
                let body = Expr::new(Node::Body(body_vals), line, body_end);
                let last = (cleanup != NONE).then(|| self.erl_body_from(self.node(cleanup).first_child, self.line(cleanup), depth));
                Node::Try(Box::new(Try { body, arms, handlers, last }))
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }
}
