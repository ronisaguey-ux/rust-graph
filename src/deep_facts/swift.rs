//! Swift off the CST: the tree `src/parser/swift.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/swift_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::swift_record::Writer;
use crate::parser::swift_tree::{
    accessor, argument, assign, bare, closure, concealed, exposed, exposes, guarded, handler, header, hides, import, item, kind, member, name,
    pattern, property, routine, selector, switched, thrown, trailed, typed, walked, Code, SWIFT_CASE, SWIFT_ENUM, SWIFT_OPEN_MEMBERS,
};

impl Walker<'_> {
    pub(crate) fn run_swift(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.s_lines(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn s_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment"
                | "pair"
                | "binary"
                | "conditional"
                | "suffixed"
                | "typed"
                | "navigation_expression"
                | "call_expression"
                | "index_expression"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.s_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.s_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn s_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let inner = || self.s_items(&self.children(last), depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => assign(self.text(rest[0]), left, self.s_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.s_nested(last, depth)),
            "binary" if rest.len() > 1 => Expr::infix(left, self.s_nested(last, depth)),
            "conditional" => match self.s_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "suffixed" => left.marked(self.text(last), line, end),
            "typed" => typed(left, self.text(last), end),
            "navigation_expression" if self.kind(last) == "identifier" => member(left, self.text(last), self.line(last)),
            "index_expression" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            "call_expression" => match self.kind(last) {
                "call_arguments" => Expr::call(left, inner(), end),
                _ => trailed(left, self.s_nested(last, depth)),
            },
            _ => left,
        }
    }

    fn s_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.s_expression(id, depth + 1)
    }

    /// The values among `parts`, without what separates or encloses them.
    fn s_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let values = parts.iter().filter(|part| self.s_is_value(**part) && self.kind(**part) != "attribute");
        values.map(|part| self.s_nested(*part, depth)).collect()
    }

    /// The statements among `parts`. What stands before one says who may use it.
    fn s_lines(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut items, mut shown, mut hidden) = (Vec::new(), false, false);
        for part in parts.iter().copied() {
            match self.kind(part) {
                "modifier" => {
                    let word = self.text(part);
                    shown |= exposes(word);
                    hidden |= hides(word);
                }
                "attribute" => {
                    if self.child_of_kind(part, "given_arguments").is_some() {
                        items.push(self.s_nested(part, depth));
                    }
                }
                "case_label" | "default_label" => items.push(self.s_nested(part, depth)),
                _ if self.s_is_value(part) => {
                    let mut found = self.s_nested(part, depth);
                    let was_shown = std::mem::take(&mut shown);
                    let was_hidden = std::mem::take(&mut hidden);
                    if was_shown {
                        exposed(&mut found);
                    } else if was_hidden {
                        concealed(&mut found);
                    }
                    items.push(found);
                }
                _ => {}
            }
        }
        items
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn s_is_value(&self, id: u32) -> bool {
        self.node(id).first_child != NONE
            || matches!(
                self.kind(id),
                "identifier" | "constant" | "string" | "bad_string" | "declared_name" | "type" | "implicit_member" | "key_path" | "selector"
            )
    }

    /// Last value-bearing direct child of `id` (excluding attributes), without allocating a `Vec`.
    fn s_last_value_child(&self, id: u32) -> Option<u32> {
        let mut last = None;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.s_is_value(child) && self.kind(child) != "attribute" {
                last = Some(child);
            }
            child = self.node(child).next_sibling;
        }
        last
    }

    fn s_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`, if it is there.
    fn s_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.s_find(parts, kind).map(|found| self.s_items(&self.children(found), depth))
    }

    /// The statements of the bracket `kind` among `parts`, if it is there.
    fn s_block(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.s_find(parts, kind).map(|found| self.s_lines(&self.children(found), depth))
    }

    fn s_code(&self, parts: &[u32], depth: u32) -> Option<Code> {
        let accessors = self.s_block(parts, "accessors", depth).map(Code::Accessors);
        accessors.or_else(|| self.s_block(parts, "block", depth).map(Code::Block))
    }

    /// The block of a clause.
    fn s_body(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.first().map_or(1, |first| self.line(*first));
        self.s_find(parts, "block").map_or_else(|| Expr::nothing(line, line), |block| self.s_nested(block, depth))
    }

    /// What an `if` or its like tests, and what a `for` declares.
    fn s_test(&self, parts: &[u32], depth: u32) -> Expr {
        let (mut items, mut case) = (Vec::new(), false);
        let head = parts.iter().skip(1).copied();
        for part in head.take_while(|part| !matches!(self.kind(*part), "block" | "else_clause" | "in" | "where_clause")) {
            match self.kind(part) {
                "modifier" => case |= self.text(part) == b"case",
                "," => case = false,
                _ if self.s_is_value(part) => {
                    let found = self.s_nested(part, depth);
                    items.push(if case { pattern(found) } else { found });
                }
                _ => {}
            }
        }
        let line = parts.first().map_or(1, |first| self.line(*first));
        let (from, to) = (items.first().map_or(line, |item| item.line), items.last().map_or(line, |item| item.end));
        Expr::body(items, from, to)
    }

    /// What a `case` or a `catch` tests for.
    fn s_patterns(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let tests = parts.iter().copied().filter(|part| self.s_is_value(*part) && self.kind(*part) != "block");
        let read = |part: u32| {
            let found = self.s_nested(part, depth);
            if self.kind(part) == "where_clause" { found } else { pattern(found) }
        };
        tests.map(read).collect()
    }

    /// `if a { b } else if c { d } else { e }`
    fn s_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            arms.push((Some(self.s_test(&parts, depth)), self.s_body(&parts, depth)));
            let Some(other) = self.s_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match other.get(1).copied() {
                Some(next) if matches!(self.kind(next), "if_statement" | "if_expression") => at = next,
                _ => {
                    arms.push((None, self.s_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    fn s_operand(&self, id: u32, depth: u32) -> Expr {
        let kind_name = self.kind(id);
        let line = self.line(id);
        match kind_name {
            "identifier" | "implicit_member" => return Expr::new(name(self.text(id)), line, self.end_line(id)),
            "declared_name" => return Expr::declared(bare(self.text(id)), line),
            "selector" => return selector(self.text(id), line),
            "import_declaration" => return Expr::new(import(self.text(id)), line, self.end_line(id)),
            "constant" | "string" | "bad_string" | "type" | "key_path" | "alias_declaration" => {
                return Expr::new(Node::Constant, line, self.end_line(id));
            }
            "expression_statement" => {
                return self.s_last_value_child(id).map_or_else(|| Expr::nothing(line, self.end_line(id)), |c| self.s_nested(c, depth));
            }
            "unary" => {
                let end = self.end_line(id);
                return self.s_last_value_child(id).map_or_else(|| Expr::nothing(line, end), |c| self.s_nested(c, depth).marked(b"", line, end));
            }
            "return_statement" => {
                let val = self.s_last_value_child(id).map(|c| Box::new(self.s_nested(c, depth)));
                return Expr::new(Node::Return(val), line, self.end_line(id));
            }
            "throw_statement" => {
                let val = self.s_last_value_child(id).map(|c| self.s_nested(c, depth));
                let end = self.end_line(id);
                return Expr::new(thrown(val, line, end), line, end);
            }
            "defer_statement" => {
                let end = self.end_line(id);
                let blk = self.child_of_kind(id, "block").map_or_else(|| Expr::nothing(line, line), |b| self.s_nested(b, depth));
                return Expr::new(Node::Body(vec![blk]), line, end);
            }
            "attribute" => {
                let args = self
                    .child_of_kind(id, "given_arguments")
                    .map(|g| self.s_items(&self.children(g), depth))
                    .unwrap_or_default();
                return Expr::new(Node::Merge(args), line, self.end_line(id));
            }
            _ => {}
        }
        let end = self.end_line(id);
        let parts = self.children(id);
        let items = || self.s_items(&parts, depth);
        let body = || self.s_body(&parts, depth);
        let first = parts.first().map_or(&b""[..], |first| self.text(*first));
        let node = match kind_name {
            "unary" => return items().pop().map_or_else(|| Expr::nothing(line, end), |inner| inner.marked(b"", line, end)),
            "argument" | "labelled_closure" => return argument(first, items().pop(), line),
            "closure" | "closure_with_parameters" => return self.s_closure(&parts, line, end, depth),
            "string_literal" => {
                let codes = parts.iter().filter(|part| self.kind(**part) == "interpolation");
                Node::Merge(codes.flat_map(|code| self.s_items(&self.children(*code), depth)).collect())
            }
            "tuple" => return Expr::list(items(), false, line, end),
            "collection_literal" => Node::Merge(items()),
            "attribute" => Node::Merge(self.s_inside(&parts, "given_arguments", depth).unwrap_or_default()),
            "class_declaration" | "struct_declaration" | "enum_declaration" | "protocol_declaration" | "extension_declaration"
            | "actor_declaration" => {
                let name = self.s_find(&parts, "declared_name").map(|name| self.text(name));
                let bases = parts.iter().filter(|part| self.kind(**part) == "bases").flat_map(|bases| self.children(*bases));
                let bases = bases.filter(|base| self.kind(*base) == "type").map(|base| kind(self.text(base), self.line(base)));
                let mut expr = Expr::new(header(name, bases.collect(), self.s_block(&parts, "class_body", depth).unwrap_or_default()), line, end);
                expr.swift_flags = match self.kind(id) {
                    "enum_declaration" => SWIFT_ENUM,
                    "protocol_declaration" | "extension_declaration" => SWIFT_OPEN_MEMBERS,
                    _ => 0,
                };
                return expr;
            }
            "function_declaration" => {
                let name = self.s_find(&parts, "function_name").map_or(&b""[..], |name| self.text(name));
                let params = self.s_inside(&parts, "parameters", depth).unwrap_or_default();
                let result = self.s_find(&parts, "result_type").map(|result| self.text(result));
                routine(name, params, result, self.s_code(&parts, depth), line, end)
            }
            "enum_case" => {
                let mut expr = Expr::new(item(first, self.s_inside(&parts, "parameters", depth).unwrap_or_default()), line, end);
                expr.swift_flags = SWIFT_CASE;
                return expr;
            }
            "accessor" => {
                let params = self.s_inside(&parts, "parameters", depth).unwrap_or_default();
                return accessor(first, params, self.s_block(&parts, "block", depth), line, end);
            }
            "property_declaration" => {
                let bindings = parts[1..].split(|part| self.kind(*part) == ",").filter(|binding| !binding.is_empty());
                let read = |binding: &[u32]| {
                    let to = binding.last().map_or(end, |last| self.end_line(*last));
                    property(self.s_nested(binding[0], depth), self.s_code(&binding[1..], depth), to)
                };
                Node::Body(bindings.flat_map(read).collect())
            }
            "block" => Node::Body(self.s_lines(&parts, depth)),
            "if_statement" | "if_expression" => self.s_branches(id, depth),
            "guard_statement" => {
                let other = self.s_find(&parts, "else_clause").map(|other| self.s_body(&self.children(other), depth));
                guarded(self.s_test(&parts, depth), other, line)
            }
            "while_statement" => Node::While(Box::new(self.s_test(&parts, depth)), Box::new(body())),
            "repeat_statement" => {
                let until = parts.iter().position(|part| self.kind(*part) == "while").map_or(parts.len(), |at| at + 1);
                Expr::repeated(body(), self.s_items(&parts[until..], depth).pop(), line)
            }
            "for_statement" => {
                let within = parts.iter().position(|part| self.kind(*part) == "in").map_or(parts.len(), |at| at + 1);
                let after = parts[within..].iter().filter(|part| !matches!(self.kind(**part), "where_clause" | "block"));
                let list = after.copied().find(|part| self.s_is_value(*part)).map(|list| self.s_nested(list, depth));
                let test = self.s_find(&parts, "where_clause").map(|test| self.s_nested(test, depth));
                walked(self.s_test(&parts, depth), list, test, body(), line)
            }
            "where_clause" => Node::Body(items()),
            "switch_statement" | "switch_expression" => {
                let of = parts[1..].iter().copied().find(|part| self.s_is_value(*part) && self.kind(*part) != "block");
                let of = of.map_or_else(|| Expr::nothing(line, line), |of| self.s_nested(of, depth));
                switched(of, self.s_block(&parts, "block", depth).unwrap_or_default(), line, end)
            }
            "case_label" | "default_label" => Node::Case(self.s_patterns(&parts, depth)),
            "do_statement" | "do_expression" => {
                let handlers = parts.iter().filter(|part| self.kind(**part) == "catch_clause").map(|clause| {
                    let inner = self.children(*clause);
                    handler(self.s_patterns(&inner, depth), self.s_body(&inner, depth))
                });
                match handlers.collect::<Vec<_>>() {
                    handlers if handlers.is_empty() => Node::Body(vec![body()]),
                    handlers => Node::Try(Box::new(Try { body: body(), handlers, last: None })),
                }
            }
            "defer_statement" => Node::Body(vec![body()]),
            "return_statement" => Node::Return(items().pop().map(Box::new)),
            "throw_statement" => thrown(items().pop(), line, end),
            "expression_statement" => return items().pop().unwrap_or_else(|| Expr::nothing(line, end)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `{ [a] (b) -> C in d }`
    fn s_closure(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let turn = parts.iter().position(|part| self.kind(*part) == "in").unwrap_or(0);
        let (given, rest) = parts.split_at(turn);
        let mut params = self.s_inside(given, "parameters", depth).unwrap_or_default();
        let named = given.iter().filter(|part| self.kind(**part) == "declared_name");
        params.extend(named.map(|name| Expr::declared(bare(self.text(*name)), self.line(*name))));
        let captures = self.s_inside(given, "captures", depth).unwrap_or_default();
        closure(captures, params, self.s_lines(rest, depth), line, end)
    }
}
