//! Visual Basic off the CST: the tree `src/parser/vbnet.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/vbnet_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::vbnet::holes;
use crate::parser::vbnet_record::Writer;
use crate::parser::vbnet_tree::{name, Clause, Expr, Node, Routine};

impl Walker<'_> {
    pub(crate) fn run_vbnet(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.vb_lines_of(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn vb_is_value(&self, id: u32) -> bool {
        matches!(
            self.kind(id),
            "identifier" | "constant" | "string" | "assignment" | "named_argument" | "typed" | "binary" | "unary" | "type_test"
                | "nullable" | "member" | "call" | "generic" | "array_type" | "command_call" | "with_member"
                | "parenthesized_expression" | "array" | "members" | "new_expression" | "lambda" | "query"
        )
    }

    #[inline]
    fn vb_is_chain(&self, id: u32) -> bool {
        matches!(
            self.kind(id),
            "assignment" | "named_argument" | "typed" | "binary" | "type_test" | "nullable" | "member" | "call" | "generic"
                | "array_type" | "command_call"
        )
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn vb_expression(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        if !self.vb_is_chain(id) {
            return self.vb_operand(id, depth);
        }
        let mut chain = Vec::with_capacity(4);
        let mut at = id;
        while self.vb_is_chain(at) {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            chain.push(at);
            at = first;
        }
        let mut left = self.vb_operand(at, depth);
        for at in chain.into_iter().rev() {
            left = self.vb_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn vb_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let first = self.node(id).first_child;
        if first == NONE {
            return left;
        }
        let second = self.node(first).next_sibling;
        if second == NONE {
            return left;
        }
        let mut last = second;
        let mut rest_len = 1u32;
        let mut cur = self.node(second).next_sibling;
        while cur != NONE {
            last = cur;
            rest_len += 1;
            cur = self.node(cur).next_sibling;
        }
        let right = || self.vb_expression(last, depth + 1);
        match self.kind(id) {
            "assignment" if rest_len > 1 => Expr::assign(left, right(), self.kind(second) == "update_operator"),
            "named_argument" if rest_len > 1 => Expr::new(Node::Named(Box::new(left), Box::new(right())), line, end),
            "binary" if rest_len > 1 => Expr::infix(left, right()),
            "typed" => Expr::typed(left, self.vb_declared(last, depth)),
            "member" => self.vb_member(left, last),
            "call" | "command_call" => Expr::call(left, self.vb_values_of(last, depth), end),
            "array_type" => Expr::new(Node::Array(Box::new(left), self.vb_values_of(last, depth)), line, end),
            _ => left,
        }
    }

    /// `left` and the `.a` at `id`.
    fn vb_member(&self, left: Expr, id: u32) -> Expr {
        let first = self.node(id).first_child;
        let field = if first != NONE { self.node(first).next_sibling } else { NONE };
        if field != NONE {
            Expr::member(left, name(self.text(field)), self.line(field))
        } else {
            left
        }
    }

    fn vb_values_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.vb_is_value(child) {
                out.push(self.vb_expression(child, depth + 1));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    /// The first value among children of `id`.
    fn vb_value_of(&self, id: u32, depth: u32) -> Option<Expr> {
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.vb_is_value(child) {
                return Some(self.vb_expression(child, depth + 1));
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    /// The value of a statement that must have one.
    fn vb_given_of(&self, id: u32, depth: u32) -> Expr {
        let mut child = self.node(id).first_child;
        let mut last = NONE;
        while child != NONE {
            if self.vb_is_value(child) {
                return self.vb_expression(child, depth + 1);
            }
            last = child;
            child = self.node(child).next_sibling;
        }
        let line = if last != NONE { self.end_line(last) } else { 1 };
        Expr::nothing(line, line)
    }

    /// The value among siblings starting at `start` up to (excluding) `stop`.
    fn vb_given_range(&self, start: u32, stop: u32, depth: u32) -> Expr {
        let mut child = start;
        let mut last = NONE;
        while child != stop && child != NONE {
            if self.vb_is_value(child) {
                return self.vb_expression(child, depth + 1);
            }
            last = child;
            child = self.node(child).next_sibling;
        }
        let line = if last != NONE { self.end_line(last) } else { 1 };
        Expr::nothing(line, line)
    }

    /// The type of an `as_clause`.
    fn vb_declared(&self, id: u32, depth: u32) -> Expr {
        self.vb_given_of(id, depth)
    }

    /// The statements of the body child of `id`.
    fn vb_block_of(&self, id: u32, depth: u32) -> Option<Vec<Expr>> {
        self.child_of_kind(id, "body").map(|body| self.vb_lines_of(body, depth))
    }

    fn vb_body_of(&self, id: u32, line: u32, end: u32, depth: u32) -> Expr {
        Expr::body(self.vb_block_of(id, depth).unwrap_or_default(), line, end)
    }

    fn vb_lines_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if let Some(stmt) = self.vb_statement(child, depth + 1) {
                out.push(stmt);
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    fn vb_statement(&self, id: u32, depth: u32) -> Option<Expr> {
        let (line, end) = (self.line(id), self.end_line(id));
        let given = || Box::new(self.vb_given_of(id, depth));
        let body = || Box::new(self.vb_body_of(id, line, end, depth));
        let values = || self.vb_values_of(id, depth);
        let node = match self.kind(id) {
            "attribute_list" => Node::Body(values()),
            "expression_statement" => return Some(Expr::group(values(), line, end)),
            "declaration" => {
                let mut modifiers: Vec<&[u8]> = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE && self.kind(child) == "modifier" {
                    modifiers.push(self.text(child));
                    child = self.node(child).next_sibling;
                }
                let items = if child != NONE && self.kind(child).ends_with("_definition") {
                    self.vb_statement(child, depth).into_iter().collect()
                } else {
                    values()
                };
                return Some(Expr::declared(&modifiers, items, line, end));
            }
            "typed_declaration" => return Some(Expr::declared(&[], values(), line, end)),
            "routine_definition" => return Some(self.vb_routine(id, line, end, depth)),
            "type_definition" => {
                let first = self.node(id).first_child;
                let word = if first != NONE { self.text(first) } else { b"" };
                let mut named_id = NONE;
                let mut after_dot = false;
                let mut cur = first;
                while cur != NONE {
                    match self.kind(cur) {
                        "identifier" => {
                            if named_id == NONE || after_dot {
                                named_id = cur;
                            }
                            after_dot = false;
                        }
                        "." => after_dot = true,
                        _ => after_dot = false,
                    }
                    cur = self.node(cur).next_sibling;
                }
                let named = if named_id != NONE { name(self.text(named_id)) } else { String::new() };
                return Some(Expr::class(word, named, self.vb_block_of(id, depth).unwrap_or_default(), line, end));
            }
            "if_statement" => {
                let items = self.vb_block_of(id, depth).unwrap_or_else(|| {
                    let mut out = Vec::new();
                    let mut child = self.node(id).first_child;
                    while child != NONE {
                        match self.kind(child) {
                            "inline_body" => out.extend(self.vb_lines_of(child, depth)),
                            "else_clause" => {
                                if let Some(stmt) = self.vb_statement(child, depth) {
                                    out.push(stmt);
                                }
                            }
                            _ => {}
                        }
                        child = self.node(child).next_sibling;
                    }
                    out
                });
                return Some(Expr::conditional(*given(), items, line, end));
            }
            "elseif_clause" => Node::Clause(Clause::Arm, Some(given())),
            "else_clause" => Node::Clause(Clause::Else, None),
            "finally_clause" => Node::Clause(Clause::Finally, None),
            "case_clause" if self.child_of_kind(id, "else").is_some() => Node::Clause(Clause::Else, None),
            "case_clause" => Node::Clause(Clause::Arm, Some(Box::new(Expr::new(Node::Merge(values()), line, end)))),
            "catch_clause" => {
                let test = self.child_of_kind(id, "when_clause").map(|when| self.vb_given_of(when, depth));
                return Some(Expr::caught(self.vb_value_of(id, depth), test, line, end));
            }
            "for_statement" => {
                let first = self.node(id).first_child;
                let inner = self.child_of_kind(id, "body").unwrap_or(NONE);
                let mut within = inner;
                let mut cur = first;
                while cur != inner && cur != NONE {
                    if self.kind(cur) == "in" {
                        within = cur;
                        break;
                    }
                    cur = self.node(cur).next_sibling;
                }
                let mut head = self.vb_given_range(first, within, depth);
                if within != inner {
                    head = Expr::assign(head, self.vb_given_range(within, inner, depth), false);
                }
                return Some(Expr::walked(head, *body(), line, end));
            }
            "do_statement" => {
                let mut before = None;
                let mut after = None;
                let mut seen_body = false;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    match self.kind(child) {
                        "body" => seen_body = true,
                        "while_clause" | "until_clause" => {
                            if !seen_body && before.is_none() {
                                before = Some(Box::new(self.vb_given_of(child, depth)));
                            } else if seen_body && after.is_none() {
                                after = Some(Box::new(self.vb_given_of(child, depth)));
                            }
                        }
                        _ => {}
                    }
                    child = self.node(child).next_sibling;
                }
                match (before, after) {
                    (None, Some(after)) => Node::Repeat(body(), after),
                    (before, _) => Node::While(before.unwrap_or_else(|| Box::new(Expr::nothing(line, line))), body()),
                }
            }
            "while_statement" => Node::While(given(), body()),
            "select_statement" => {
                return Some(Expr::choice(*given(), self.vb_block_of(id, depth).unwrap_or_default(), line, end));
            }
            "try_statement" => return Some(Expr::attempt(self.vb_block_of(id, depth).unwrap_or_default(), line, end)),
            "with_statement" => Node::With(given(), body()),
            "using_statement" => {
                return Some(Expr::headed(Expr::new(Node::Declare(values()), line, line), body().node, line, end));
            }
            "synclock_statement" => {
                return Some(Expr::headed(Expr::new(Node::Merge(vec![*given()]), line, line), body().node, line, end));
            }
            "return_statement" | "yield_statement" => Node::Return(self.vb_value_of(id, depth).map(Box::new)),
            "throw_statement" | "error_statement" | "erase_statement" | "remove_handler_statement" => Node::Merge(values()),
            "raise_event_statement" => return Some(*given()),
            "add_handler_statement" => return Some(Expr::handled(values(), line, end)),
            "redim_statement" => {
                let preserve = self.child_of_kind(id, "preserve").is_some();
                return Some(Expr::resized(values(), preserve, line, end));
            }
            "imports_statement" => Expr::imported(&values()),
            "inherits_statement" | "implements_statement" => {
                Node::Clause(Clause::Bases, Some(Box::new(Expr::new(Node::List(values()), line, end))))
            }
            _ => return None,
        };
        Some(Expr::new(node, line, end))
    }

    fn vb_routine(&self, id: u32, line: u32, end: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let word = if first != NONE { self.text(first) } else { b"" };
        let mut cur = if first != NONE { self.node(first).next_sibling } else { NONE };
        let mut full_name = String::new();
        if cur != NONE && self.kind(cur) == "identifier" {
            full_name = name(self.text(cur));
            cur = self.node(cur).next_sibling;
            while cur != NONE && self.kind(cur) == "." {
                cur = self.node(cur).next_sibling;
                if cur != NONE && self.kind(cur) == "identifier" {
                    full_name.push('.');
                    full_name.push_str(&name(self.text(cur)));
                    cur = self.node(cur).next_sibling;
                }
            }
        }
        let value = self.child_of_kind(id, "initial_value").and_then(|v| self.vb_value_of(v, depth));
        let routine = Routine {
            name: Some(if full_name.is_empty() { name(word) } else { full_name }),
            params: self.child_of_kind(id, "parameters").map(|p| self.vb_values_of(p, depth)).unwrap_or_default(),
            result: self.child_of_kind(id, "as_clause").map(|of| self.vb_given_of(of, depth)),
            body: self.vb_block_of(id, depth).map(|items| Expr::body(items, line, end)),
            handles: self.child_of_kind(id, "handles_clause").map(|h| self.vb_values_of(h, depth)).unwrap_or_default(),
            ..Routine::default()
        };
        Expr::routine(word, routine, value, line, end)
    }

    fn vb_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let node = match self.kind(id) {
            "identifier" => Node::Name(name(self.text(id))),
            "string" => holes(self.text(id), line, depth),
            "unary" => return Expr::prefixed(self.vb_given_of(id, depth), line),
            "with_member" => {
                let first = self.node(id).first_child;
                if first == NONE {
                    return Expr::nothing(line, end);
                }
                let subject = Expr::new(Node::Subject, line, line);
                return self.vb_member(subject, first);
            }
            "parenthesized_expression" => return Expr::group(self.vb_values_of(id, depth), line, end),
            "array" | "members" => Node::List(self.vb_values_of(id, depth)),
            "new_expression" => return self.vb_creation(id, line, end, depth),
            "lambda" => {
                let result = match self.child_of_kind(id, "lambda_branch") {
                    Some(inner) => {
                        let mut values = self.vb_values_of(inner, depth).into_iter();
                        let mut next = || values.next().unwrap_or_else(|| Expr::nothing(line, line));
                        let mut arms = vec![(Some(next()), next())];
                        if self.child_of_kind(inner, "else").is_some() {
                            arms.push((None, next()));
                        }
                        Some(Expr::new(Node::Branch(arms), line, end))
                    }
                    None => self.vb_block_of(id, depth).map(|items| Expr::body(items, line, end)),
                };
                Node::Routine(Box::new(Routine {
                    params: self.child_of_kind(id, "parameters").map(|p| self.vb_values_of(p, depth)).unwrap_or_default(),
                    body: result.or_else(|| self.vb_value_of(id, depth)),
                    ..Routine::default()
                }))
            }
            "query" => {
                let mut items = Vec::new();
                let mut part = self.node(id).first_child;
                while part != NONE {
                    if self.kind(part) == "query_source" {
                        let list = self.vb_given_of(part, depth);
                        let target = items.pop();
                        items.push(Expr::drawn(target, list));
                    } else if self.vb_is_value(part) {
                        items.push(self.vb_expression(part, depth + 1));
                    }
                    part = self.node(part).next_sibling;
                }
                Node::Query(items)
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn vb_creation(&self, id: u32, line: u32, end: u32, depth: u32) -> Expr {
        let mut class: Option<Expr> = None;
        if let Some(tn) = self.child_of_kind(id, "type_name") {
            let mut part = self.node(tn).first_child;
            while part != NONE {
                class = match (self.kind(part), class) {
                    ("identifier", _) => Some(Expr::new(Node::Name(name(self.text(part))), line, self.line(part))),
                    ("member_access", Some(class)) => Some(self.vb_member(class, part)),
                    (_, class) => class,
                };
                part = self.node(part).next_sibling;
            }
        }
        let mut array = false;
        let mut args = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            match self.kind(child) {
                "bounds" => {
                    array = true;
                    args.extend(self.vb_values_of(child, depth));
                }
                "call_arguments" => args.extend(self.vb_values_of(child, depth)),
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
        let held = self.child_of_kind(id, "initializer").unwrap_or(id);
        let values_node = self.child_of_kind(held, "members").or_else(|| self.child_of_kind(held, "array"));
        let values = values_node.map(|n| self.vb_values_of(n, depth)).unwrap_or_default();
        Expr::made_by(class, args, array, values, line, end)
    }
}
