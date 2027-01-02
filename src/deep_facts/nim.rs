//! Nim off the CST: the tree `src/parser/nim.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/nim_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::nim_record::Writer;
use crate::parser::nim_tree::{imported, imported_from, name, unquoted, Bound, Expr, Node, Routine, Try};

struct Siblings<'a, 'b> {
    walker: &'a Walker<'b>,
    next: u32,
}

impl Iterator for Siblings<'_, '_> {
    type Item = u32;

    #[inline]
    fn next(&mut self) -> Option<u32> {
        if self.next == NONE {
            return None;
        }
        let id = self.next;
        self.next = self.walker.node(id).next_sibling;
        Some(id)
    }
}

impl<'b> Walker<'b> {
    #[inline]
    fn nim_children(&self, id: u32) -> Siblings<'_, 'b> {
        Siblings { walker: self, next: self.node(id).first_child }
    }

    pub(crate) fn run_nim(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.nim_items_of(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn nim_is_chain(kind: &str) -> bool {
        matches!(
            kind,
            "assignment" | "pair" | "call_with_block" | "binary" | "exported" | "annotated" | "member" | "call"
                | "element_reference" | "prefixed_string" | "command_call"
        )
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn nim_expression(&self, id: u32, depth: u32) -> Expr {
        if !Self::nim_is_chain(self.kind(id)) {
            return self.nim_operand(id, depth);
        }
        let mut stack = [0u32; 8];
        let mut len = 0usize;
        let mut overflow: Vec<u32> = Vec::new();
        let mut at = id;
        loop {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            if len < stack.len() {
                stack[len] = at;
                len += 1;
            } else {
                overflow.push(at);
            }
            at = first;
            if !Self::nim_is_chain(self.kind(at)) {
                break;
            }
        }
        let mut left = self.nim_operand(at, depth);
        for &at in overflow.iter().rev() {
            left = self.nim_step(left, at, depth);
        }
        for &at in stack[..len].iter().rev() {
            left = self.nim_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn nim_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let rest_first = if first == NONE { NONE } else { self.node(first).next_sibling };
        if rest_first == NONE {
            return left;
        }
        let mut last = rest_first;
        let mut rest_len = 1usize;
        let mut cur = self.node(rest_first).next_sibling;
        while cur != NONE {
            last = cur;
            rest_len += 1;
            cur = self.node(cur).next_sibling;
        }
        let (line, end) = (left.line, self.end_line(id));
        match self.kind(id) {
            "assignment" if rest_len > 1 => Expr::assign(self.text(rest_first), left, self.nim_nested(last, depth)),
            "pair" if rest_len > 1 => Expr::pair(left, self.nim_nested(last, depth)),
            "binary" if rest_len > 1 => Expr::infix(self.text(rest_first), left, self.nim_nested(last, depth)),
            "member" if rest_len > 1 => Expr::member(left, name(self.text(last)), self.line(last)),
            "call" | "command_call" => Expr::call(left, self.nim_items_of(last, depth), end),
            "element_reference" => {
                Expr::new(Node::Index(Box::new(left), self.nim_items_of(last, depth)), line, end)
            }
            "prefixed_string" => {
                let text = Expr::new(unquoted(self.text(last)), self.line(last), end);
                Expr::call(left, vec![text], end)
            }
            "call_with_block" => {
                let mut given = None;
                let mut first_body = Some(self.nim_body_of(last, line, depth));
                let mut parts: Vec<Expr> = Vec::new();
                for part in self.nim_children(last) {
                    let k = self.kind(part);
                    if given.is_none() && k == "parameters" {
                        given = Some(part);
                    } else if k.ends_with("_clause") {
                        if let Some(head) = first_body.take() {
                            parts.push(head);
                        }
                        parts.push(self.nim_body_of(part, self.line(part), depth));
                    }
                }
                let params = given.map_or_else(Vec::new, |given| self.nim_items_of(given, depth));
                let body = match first_body {
                    Some(only) => only,
                    None => Expr::body(parts, line, end),
                };
                Expr::block(left, params, body, end)
            }
            "exported" => Expr::new(Node::Exported(Box::new(left)), line, end),
            _ => left,
        }
    }

    fn nim_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.nim_expression(id, depth + 1)
    }

    /// The values and the statements among the children of `id`, without what
    /// separates or encloses them.
    fn nim_items_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.nim_children(id).filter(|part| self.nim_is_value(*part)).map(|part| self.nim_nested(part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn nim_is_value(&self, id: u32) -> bool {
        self.node(id).first_child != NONE || matches!(self.kind(id), "identifier" | "constant" | "string")
    }

    /// The statements of the body among the children of `id`, if they hold one.
    fn nim_body_of(&self, id: u32, line: u32, depth: u32) -> Expr {
        let (mut suite, mut inline_body, mut last) = (None, None, NONE);
        for part in self.nim_children(id) {
            last = part;
            match self.kind(part) {
                "suite" if suite.is_none() => suite = Some(part),
                "inline_body" if inline_body.is_none() => inline_body = Some(part),
                _ => {}
            }
        }
        let end = if last == NONE { line } else { self.end_line(last) };
        let items = suite.or(inline_body).map_or_else(Vec::new, |body| self.nim_items_of(body, depth));
        Expr::body(items, line, end)
    }

    /// `a, b: int = c`, flat among the children of what holds it.
    fn nim_list_iter(&self, iter: impl Iterator<Item = u32>, depth: u32) -> Expr {
        let (mut first, mut last) = (NONE, NONE);
        let mut items = Vec::new();
        for part in iter {
            if first == NONE {
                first = part;
            }
            last = part;
            if self.nim_is_value(part) {
                items.push(self.nim_nested(part, depth));
            }
        }
        let line = if first == NONE { 1 } else { self.line(first) };
        let end = if last == NONE { line } else { self.end_line(last) };
        Expr::list(items, line, end)
    }

    fn nim_section_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        if let Some(suite) = self.nim_children(id).find(|part| self.kind(*part) == "suite") {
            return self.nim_items_of(suite, depth);
        }
        let first = self.node(id).first_child;
        let second = if first == NONE { NONE } else { self.node(first).next_sibling };
        if second != NONE {
            vec![self.nim_list_iter(Siblings { walker: self, next: second }, depth)]
        } else {
            Vec::new()
        }
    }

    #[inline]
    fn nim_is_head_stop(&self, id: u32) -> bool {
        matches!(self.kind(id), "then_colon" | "suite" | "inline_body" | "of_clause" | "elif_clause" | "else_clause")
    }

    /// The parts before the `:` that opens a body, without the first word.
    fn nim_head_list(&self, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let start = if first == NONE { NONE } else { self.node(first).next_sibling };
        self.nim_list_iter(Siblings { walker: self, next: start }.take_while(|part| !self.nim_is_head_stop(*part)), depth)
    }

    fn nim_arm_of(&self, id: u32, line: u32, depth: u32) -> (Option<Expr>, Expr) {
        let test = self.nim_head_list(id, depth);
        (Some(test), self.nim_body_of(id, line, depth))
    }

    /// The `of`, `elif` and `else` clauses among the children of `id`.
    fn nim_others_of(&self, id: u32, arms: &mut Vec<(Option<Expr>, Expr)>, depth: u32) {
        for part in self.nim_children(id) {
            match self.kind(part) {
                "of_clause" | "elif_clause" => arms.push(self.nim_arm_of(part, self.line(part), depth)),
                "else_clause" => arms.push((None, self.nim_body_of(part, self.line(part), depth))),
                _ => {}
            }
        }
    }

    fn nim_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let second = || {
            let first = self.node(id).first_child;
            let s = if first == NONE { NONE } else { self.node(first).next_sibling };
            if s == NONE { Expr::nothing(line, line) } else { self.nim_nested(s, depth) }
        };
        let node = match self.kind(id) {
            "identifier" => Node::Name(name(self.text(id))),
            "string" => unquoted(self.text(id)),
            "constant" => Node::Constant,
            "unary" => {
                let first = self.node(id).first_child;
                let s = if first == NONE { NONE } else { self.node(first).next_sibling };
                if s != NONE {
                    return Expr::prefixed(self.text(first), self.nim_nested(s, depth), line);
                }
                Node::Constant
            }
            "parenthesized_expression" => {
                let mut statements = false;
                let mut items = Vec::new();
                for part in self.nim_children(id) {
                    if self.kind(part) == ";" {
                        statements = true;
                    } else if self.nim_is_value(part) {
                        items.push(self.nim_nested(part, depth));
                    }
                }
                return Expr::group(items, statements, line, end);
            }
            "array" => Node::List(self.nim_items_of(id, depth)),
            "table" => Node::Table(self.nim_items_of(id, depth)),
            "expression_statement" => return self.nim_list_iter(self.nim_children(id), depth),
            "import_statement" | "export_statement" => {
                let names: Vec<Expr> = self
                    .nim_children(id)
                    .take_while(|part| self.kind(*part) != "except")
                    .filter(|part| self.nim_is_value(*part))
                    .map(|part| self.nim_nested(part, depth))
                    .collect();
                if self.kind(id) == "export_statement" { Node::Export(names) } else { imported(&names, Bound::Open) }
            }
            "include_statement" => imported(&self.nim_items_of(id, depth), Bound::Included),
            "from_statement" => {
                let items: Vec<Expr> = self
                    .nim_children(id)
                    .skip_while(|part| self.kind(*part) != "import")
                    .filter(|part| self.nim_is_value(*part))
                    .map(|part| self.nim_nested(part, depth))
                    .collect();
                imported_from(&second(), &items)
            }
            "type_section" => Node::Types(self.nim_section_of(id, depth)),
            "const_section" | "let_section" | "var_section" | "using_section" => Node::Body(self.nim_section_of(id, depth)),
            "if_statement" | "when_statement" => {
                let mut arms = vec![self.nim_arm_of(id, line, depth)];
                self.nim_others_of(id, &mut arms, depth);
                Node::Branch(arms)
            }
            "case_statement" => {
                let mut arms = Vec::new();
                self.nim_others_of(id, &mut arms, depth);
                Expr::choice(self.nim_head_list(id, depth), arms, line, end)
            }
            "while_statement" => {
                Node::While(Box::new(self.nim_head_list(id, depth)), Box::new(self.nim_body_of(id, line, depth)))
            }
            "for_statement" => {
                let first = self.node(id).first_child;
                let start = if first == NONE { NONE } else { self.node(first).next_sibling };
                let (mut t_first, mut t_last, mut in_node) = (NONE, NONE, NONE);
                let mut t_items = Vec::new();
                for part in (Siblings { walker: self, next: start }) {
                    if self.nim_is_head_stop(part) {
                        break;
                    }
                    if self.kind(part) == "in" {
                        in_node = part;
                        break;
                    }
                    if t_first == NONE {
                        t_first = part;
                    }
                    t_last = part;
                    if self.nim_is_value(part) {
                        t_items.push(self.nim_nested(part, depth));
                    }
                }
                let t_line = if t_first == NONE { 1 } else { self.line(t_first) };
                let t_end = if t_last == NONE { t_line } else { self.end_line(t_last) };
                let target = Expr::list(t_items, t_line, t_end);
                let list = self.nim_list_iter(
                    Siblings { walker: self, next: in_node }.take_while(|part| !self.nim_is_head_stop(*part)),
                    depth,
                );
                Expr::walked(target, list, self.nim_body_of(id, line, depth))
            }
            "try_statement" => self.nim_attempt_of(id, line, depth),
            "block_statement" | "defer_statement" | "static_statement" => return self.nim_body_of(id, line, depth),
            "return_statement" => {
                let first = self.node(id).first_child;
                let has_second = first != NONE && self.node(first).next_sibling != NONE;
                Node::Return(has_second.then(|| Box::new(second())))
            }
            "discard_statement" | "raise_statement" | "yield_statement" => Node::Merge(vec![second()]),
            "cast_expression" => {
                let given = self.nim_children(id).find(|part| self.kind(*part) == "call_arguments");
                Node::Merge(given.map_or_else(Vec::new, |given| self.nim_items_of(given, depth)))
            }
            "object_type" => {
                let base = self
                    .nim_children(id)
                    .find(|part| self.kind(*part) == "inherit")
                    .map(|part| self.node(part).next_sibling)
                    .filter(|next| *next != NONE);
                Node::Object(base.map(|base| Box::new(self.nim_nested(base, depth))))
            }
            "routine_definition" => self.nim_routine_of(id, line, depth),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn nim_attempt_of(&self, id: u32, line: u32, depth: u32) -> Node {
        let mut found = Try { body: self.nim_body_of(id, line, depth), handlers: Vec::new(), last: None };
        for part in self.nim_children(id) {
            match self.kind(part) {
                "except_clause" => {
                    let name = self.nim_head_list(part, depth).rescued();
                    found.handlers.push((name, self.nim_body_of(part, self.line(part), depth)));
                }
                "finally_clause" => found.last = Some(self.nim_body_of(part, self.line(part), depth)),
                _ => {}
            }
        }
        Node::Try(Box::new(found))
    }

    fn nim_routine_of(&self, id: u32, line: u32, depth: u32) -> Node {
        let (mut named, mut params_node, mut exported, mut returns, mut has_body) = (None, None, false, false, false);
        for (idx, part) in self.nim_children(id).enumerate() {
            let k = self.kind(part);
            if idx == 1 && k == "identifier" {
                named = Some(part);
            }
            match k {
                "parameters" if params_node.is_none() => params_node = Some(part),
                "export_mark" => exported = true,
                "result_type" => returns = true,
                "body_equals" => has_body = true,
                _ => {}
            }
        }
        Node::Routine(Box::new(Routine {
            name: named.map(|named| name(self.text(named))),
            exported,
            params: params_node.map_or_else(Vec::new, |given| self.nim_items_of(given, depth)),
            returns,
            body: has_body.then(|| self.nim_body_of(id, line, depth)),
        }))
    }
}
