//! Awk off the CST: the tree `src/parser/awk.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/awk_record.rs`, for both readers.

use super::*;
use crate::parser::awk_record::Writer;
use crate::parser::awk_tree::{bare, directive, exit, field, got, named, prefixed, printed, program, routine, rule, string_text};
use crate::parser::d_tree::{Expr, Node};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_awk(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.awk_children_items(self.stack[0].node, 0);
            Writer::write(self, &program(items, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn awk_has_children(&self, id: u32) -> bool {
        self.node(id).first_child != NONE
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn awk_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "conditional" | "binary" | "pipe_getline" | "concatenation" | "update" | "call" | "index"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.awk_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.awk_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn awk_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        match self.kind(id) {
            "assignment" if rest.len() > 1 => Expr::assign(self.text(rest[0]), left, self.awk_nested(last, depth)),
            "conditional" => match self.awk_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "binary" if rest.len() > 1 => Expr::infix(left, self.awk_nested(last, depth)),
            "concatenation" => Expr::infix(left, self.awk_nested(last, depth)),
            "pipe_getline" => self.awk_read(last, Some(left), depth),
            "update" => left.marked(self.text(last), line, end),
            "call" => Expr::call(left, self.awk_children_items(last, depth), end),
            "index" => Expr::new(Node::Index(Box::new(left), self.awk_children_items(last, depth)), line, end),
            _ => left,
        }
    }

    fn awk_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.awk_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn awk_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.awk_is_value(**part)).map(|part| self.awk_nested(*part, depth)).collect()
    }

    /// The values and statements directly under `id`, without allocating an
    /// intermediate child-id buffer.
    fn awk_children_items(&self, id: u32, depth: u32) -> Vec<Expr> {
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.awk_is_value(child) {
                out.push(self.awk_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn awk_is_value(&self, id: u32) -> bool {
        matches!(self.kind(id), "identifier" | "bare_call" | "constant" | "bad_string" | "declared_name" | "directive")
            || self.awk_has_children(id)
    }

    fn awk_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`.
    fn awk_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Vec<Expr> {
        self.awk_find(parts, kind).map_or_else(Vec::new, |found| self.awk_children_items(found, depth))
    }

    fn awk_block(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.awk_find(parts, "block").map(|block| self.awk_nested(block, depth))
    }

    /// What an `if` or its like tests.
    fn awk_test(&self, parts: &[u32], depth: u32) -> Expr {
        match self.awk_find(parts, "head") {
            Some(head) => Expr::list(self.awk_children_items(head, depth), false, self.line(head), self.end_line(head)),
            None => Expr::list(Vec::new(), false, 1, 1),
        }
    }

    /// The statement that a clause holds, or nothing.
    fn awk_body(&self, parts: &[u32], depth: u32) -> Expr {
        let is_body = |part: &&u32| !matches!(self.kind(**part), "head" | "each_head" | "else_clause") && self.awk_has_children(**part);
        let line = parts.first().map_or(1, |first| self.line(*first));
        let found = parts.iter().skip(1).find(is_body);
        found.map_or_else(|| Expr::nothing(line, line), |body| self.awk_nested(*body, depth))
    }

    /// `if (a) b; else if (c) d; else e`
    fn awk_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            arms.push((Some(self.awk_test(&parts, depth)), self.awk_body(&parts, depth)));
            let Some(other) = self.awk_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match self.awk_find(&other, "if_statement") {
                Some(next) => at = next,
                None => {
                    arms.push((None, self.awk_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    /// `getline a < b`, after what is piped into it.
    fn awk_read(&self, id: u32, piped: Option<Expr>, depth: u32) -> Expr {
        let parts = self.children(id);
        let at = parts.iter().position(|part| self.kind(*part) == "<").unwrap_or(parts.len());
        let target = self.awk_items(&parts[..at], depth).pop();
        let from = self.awk_items(&parts[at..], depth).pop();
        got(target, piped.or(from), self.line(id), self.end_line(id))
    }

    fn awk_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        match self.kind(id) {
            "identifier" => return named(self.text(id), line),
            "bare_call" => return bare(self.text(id), line),
            "declared_name" => return Expr::declared(self.text(id), line),
            "directive" => return Expr::new(directive(self.text(id)), line, end),
            "getline_expression" => return self.awk_read(id, None, depth),
            "if_statement" => return Expr::new(self.awk_branches(id, depth), line, end),
            "parenthesized_expression" => return Expr::list(self.awk_children_items(id, depth), false, line, end),
            "expression_statement" => return Expr::list(self.awk_children_items(id, depth), true, line, end),
            "exit_statement" => return exit(self.awk_children_items(id, depth).pop(), line, end),
            "return_statement" => return Expr::new(Node::Return(self.awk_children_items(id, depth).pop().map(Box::new)), line, end),
            "delete_statement" => return Expr::new(Node::Merge(self.awk_children_items(id, depth)), line, end),
            "case_label" => return Expr::new(Node::Case(self.awk_children_items(id, depth)), line, end),
            "block" | "begin_block" | "end_block" | "beginfile_block" | "endfile_block" => {
                return Expr::new(Node::Body(self.awk_children_items(id, depth)), line, end);
            }
            "constant" => {
                return match string_text(self.text(id)) {
                    Some(text) => Expr::new(Node::Text(text), line, end),
                    None => Expr::nothing(line, end),
                };
            }
            "bad_string" => return Expr::nothing(line, end),
            _ => {}
        }
        let parts = self.children(id);
        let word = || parts.first().map_or(&b""[..], |word| self.text(*word));
        let node = match self.kind(id) {
            "unary" => return prefixed(word(), self.awk_items(&parts, depth).pop().unwrap_or_else(|| Expr::nothing(end, end)), line, end),
            "field_expression" => {
                let whole = parts.last().is_some_and(|last| self.text(*last) == b"0");
                return field(self.awk_items(&parts, depth).pop().unwrap_or_else(|| Expr::nothing(end, end)), whole, line, end);
            }
            "pattern_rule" => {
                let body = self.awk_block(&parts, depth);
                let tests = parts
                    .iter()
                    .copied()
                    .filter(|&part| self.kind(part) != "block" && self.awk_is_value(part))
                    .map(|part| self.awk_nested(part, depth))
                    .collect();
                return rule(tests, body, line, end);
            }
            "function_definition" => {
                let name = self.awk_find(&parts, "routine_name").map(|name| self.text(name));
                return routine(name, self.awk_inside(&parts, "parameters", depth), self.awk_block(&parts, depth), line, end);
            }
            "print_statement" => {
                let mut to = Vec::new();
                let mut call_args = None;
                for &part in &parts {
                    match self.kind(part) {
                        "redirection" => to.extend(self.awk_children_items(part, depth)),
                        "call_arguments" if call_args.is_none() => call_args = Some(part),
                        _ => {}
                    }
                }
                let values = match call_args {
                    Some(args) => self.awk_children_items(args, depth),
                    None => parts
                        .iter()
                        .copied()
                        .filter(|&part| self.kind(part) != "redirection" && self.awk_is_value(part))
                        .map(|part| self.awk_nested(part, depth))
                        .collect(),
                };
                return printed(word(), values, to, line, end);
            }
            "while_statement" => Node::While(Box::new(self.awk_test(&parts, depth)), Box::new(self.awk_body(&parts, depth))),
            "do_statement" => {
                let test = self
                    .awk_find(&parts, "head")
                    .map(|head| Expr::list(self.awk_children_items(head, depth), false, self.line(head), self.end_line(head)));
                Expr::repeated(self.awk_body(&parts, depth), test, line)
            }
            "for_statement" => self.awk_loop(&parts, line, depth),
            "switch_statement" => {
                let body = self.awk_block(&parts, depth).unwrap_or_else(|| Expr::nothing(line, line));
                Expr::switched(self.awk_test(&parts, depth), body, line, end)
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `for (a; b; c) d`, `for (a in b) c`
    fn awk_loop(&self, parts: &[u32], line: u32, depth: u32) -> Node {
        let body = self.awk_body(parts, depth);
        if let Some(each_id) = self.awk_find(parts, "each_head") {
            let each = self.children(each_id);
            let at = each.iter().position(|part| self.kind(*part) == "in").unwrap_or(each.len());
            let lhs_count = each[..at].iter().filter(|part| self.awk_is_value(**part)).count();
            return Expr::walked(self.awk_items(&each, depth), lhs_count, body, line);
        }
        let head = self.awk_find(parts, "head").map_or_else(Vec::new, |head| self.children(head));
        let head = head.split(|part| self.kind(*part) == "statement_end").map(|part| self.awk_items(part, depth)).collect();
        Expr::counted(head, body, line)
    }
}
