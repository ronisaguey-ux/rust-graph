//! Solidity off the CST: the tree `src/parser/solidity.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/solidity_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{name, Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::solidity_record::Writer;
use crate::parser::solidity_tree::{call, contained, declaration, import, listed, prefixed, tried, using, Signature};

impl Walker<'_> {
    pub(crate) fn run_solidity(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.sol_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn sol_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "pair" | "assignment" | "conditional" | "binary" | "update" | "member" | "call_with_options" | "call" | "element_reference"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.sol_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.sol_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn sol_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let inner = || self.sol_items(&self.children(last), depth);
        match self.kind(id) {
            "pair" if rest.len() > 1 => Expr::pair(left, self.sol_nested(last, depth)),
            "assignment" if rest.len() > 1 => {
                let op = self.text(rest[0]);
                Expr::assign(if op == b":=" { b"=" } else { op }, left, self.sol_nested(last, depth))
            }
            "conditional" => match self.sol_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "binary" if rest.len() > 1 => Expr::infix(left, self.sol_nested(last, depth)),
            "update" => left.marked(self.text(last), line, end),
            "member" if rest.len() > 1 => Expr::member(left, self.text(last), self.line(last)),
            "call_with_options" => Expr::new(Node::Instance(Box::new(left), inner()), line, end),
            "call" => call(left, inner(), end),
            "element_reference" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            _ => left,
        }
    }

    fn sol_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.sol_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn sol_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.sol_is_value(**part)).map(|part| self.sol_nested(*part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn sol_is_value(&self, id: u32) -> bool {
        matches!(self.kind(id), "identifier" | "constant" | "declared_name" | "key") || !self.children(id).is_empty()
    }

    fn sol_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    fn sol_text(&self, parts: &[u32], kind: &str) -> Option<&[u8]> {
        self.sol_find(parts, kind).map(|found| self.text(found))
    }

    /// The items of the bracket `kind` among `parts`.
    fn sol_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Vec<Expr> {
        self.sol_find(parts, kind).map_or_else(Vec::new, |found| self.sol_items(&self.children(found), depth))
    }

    fn sol_block(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.sol_find(parts, "block").map(|block| self.sol_nested(block, depth))
    }

    /// The value that stands among `parts` outside of all brackets.
    fn sol_valued(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        let shapes = ["block", "head", "else_clause", "case_clause", "catch_clause", "returns"];
        let found = parts.iter().find(|part| self.sol_is_value(**part) && !shapes.contains(&self.kind(**part)));
        found.map(|found| self.sol_nested(*found, depth))
    }

    /// What an `if` or its like tests. In Yul it stands without brackets.
    fn sol_test(&self, parts: &[u32], depth: u32) -> Expr {
        match self.sol_find(parts, "head") {
            Some(head) => Expr::list(self.sol_inside(parts, "head", depth), false, self.line(head), self.end_line(head)),
            None => self.sol_valued(parts, depth).unwrap_or_else(|| Expr::nothing(1, 1)),
        }
    }

    /// The statement that a clause holds: the last of `parts`, if it is one.
    fn sol_body(&self, parts: &[u32], depth: u32) -> Expr {
        let found = parts.iter().skip(1).rfind(|part| !matches!(self.kind(**part), "head" | "else_clause") && !self.children(**part).is_empty());
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.sol_nested(*body, depth))
    }

    /// `if (a) b; else if (c) d; else e;`
    fn sol_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            let test = self.sol_test(&parts, depth);
            let body = if self.sol_find(&parts, "head").is_some() { Some(self.sol_body(&parts, depth)) } else { self.sol_block(&parts, depth) };
            arms.push((Some(test), body.unwrap_or_else(|| Expr::nothing(self.line(at), self.line(at)))));
            let Some(other) = self.sol_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match self.sol_find(&other, "if_statement") {
                Some(next) => at = next,
                None => {
                    arms.push((None, self.sol_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    fn sol_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let items = || self.sol_items(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => name(self.text(id)),
            "declared_name" | "key" => return Expr::declared(self.text(id), line),
            "declaration" => {
                let named = self.sol_find(&parts, "declared_name");
                let of = parts.first().map_or(&b""[..], |of| self.text(*of));
                return declaration(of, named.map(|name| self.text(name)), line, named.map_or(end, |name| self.line(name)));
            }
            "unary" => {
                let op = parts.first().map_or(&b""[..], |op| self.text(*op));
                let inner = items().pop().unwrap_or_else(|| Expr::nothing(end, end));
                return prefixed(op, inner, line, end);
            }
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "expression_statement" => return listed(items(), line, end),
            "array" | "named_arguments" => Node::Merge(items()),
            "block" => Node::Body(items()),
            "import_directive" => import(parts.first().map_or(&b""[..], |import| self.text(*import))),
            "using_directive" => using(parts.first().map_or(&b""[..], |using| self.text(*using)), line),
            "contract_definition" => {
                let bases = parts.iter().filter(|part| self.kind(**part) == "bases").flat_map(|bases| self.children(*bases));
                let bases = self.sol_items(&bases.collect::<Vec<u32>>(), depth);
                contained(self.sol_text(&parts, "declared_name"), bases, self.sol_inside(&parts, "members", depth))
            }
            "struct_definition" | "enum_definition" | "event_definition" | "error_definition" | "type_definition" => {
                contained(self.sol_text(&parts, "declared_name"), Vec::new(), Vec::new())
            }
            "function_definition" | "modifier_definition" => return self.sol_routine(&parts, line, end, depth),
            "if_statement" => self.sol_branches(id, depth),
            "while_statement" => Node::While(Box::new(self.sol_test(&parts, depth)), Box::new(self.sol_body(&parts, depth))),
            "do_statement" => {
                let test = self.sol_find(&parts, "head").map(|_| self.sol_test(&parts, depth));
                Expr::repeated(self.sol_body(&parts, depth), test, line)
            }
            "for_statement" => self.sol_counted(&parts, line, depth),
            "switch_statement" => {
                let mut cases = Vec::new();
                for case in parts.iter().copied().filter(|part| self.kind(*part) == "case_clause") {
                    let inner = self.children(case);
                    let value = self.sol_valued(&inner, depth).into_iter().collect();
                    cases.push(Expr::new(Node::Case(value), self.line(case), self.end_line(case)));
                    cases.extend(self.sol_block(&inner, depth));
                }
                Expr::switched(self.sol_test(&parts, depth), Expr::body(cases, line, end), line, end)
            }
            "try_statement" => self.sol_attempt(&parts, line, end, depth),
            "return_statement" => Node::Return(items().pop().map(Box::new)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `for (a; b; c) d`, and `for { a } b { c } { d }` in Yul.
    fn sol_counted(&self, parts: &[u32], line: u32, depth: u32) -> Node {
        if let Some(head) = self.sol_find(parts, "head") {
            let head = self.children(head);
            let head = head.split(|part| self.kind(*part) == ";").map(|part| self.sol_items(part, depth)).collect();
            return Expr::counted(head, self.sol_body(parts, depth), line);
        }
        let mut blocks = parts.iter().filter(|part| self.kind(**part) == "block").map(|block| self.sol_nested(*block, depth));
        let first = blocks.next();
        let head = [first, self.sol_valued(parts, depth), blocks.next()];
        let head = head.into_iter().map(|part| part.into_iter().collect()).collect();
        Expr::counted(head, blocks.next().unwrap_or_else(|| Expr::nothing(line, line)), line)
    }

    fn sol_attempt(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Node {
        let results = self.sol_find(parts, "returns").map_or_else(Vec::new, |returns| self.children(returns));
        let results = self.sol_inside(&results, "parameters", depth);
        let body = tried(self.sol_valued(parts, depth), results, self.sol_block(parts, depth), line, end);
        let mut found = Try { body, handlers: Vec::new(), last: None };
        for part in parts.iter().copied().filter(|part| self.kind(*part) == "catch_clause") {
            let inner = self.children(part);
            let mut names = Vec::new();
            self.sol_inside(&inner, "parameters", depth).iter().for_each(|item| item.names(&mut names));
            let body = self.sol_block(&inner, depth).unwrap_or_else(|| Expr::nothing(self.line(part), self.line(part)));
            found.handlers.push((names.pop(), body));
        }
        Node::Try(Box::new(found))
    }

    /// `parts` are the name of a function and what follows it.
    fn sol_routine(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let mut found = Signature::default();
        for part in parts.iter().copied() {
            match self.kind(part) {
                "parameters" => found.params = self.sol_items(&self.children(part), depth),
                "attribute" => found.attribute(self.text(part)),
                "returns" => found.results = self.sol_inside(&self.children(part), "parameters", depth),
                "results" => found.results.extend(self.sol_items(&self.children(part), depth)),
                "block" => {}
                _ if self.sol_is_value(part) => found.around.push(self.sol_nested(part, depth)),
                _ => {}
            }
        }
        found.define(self.sol_text(parts, "routine_name"), self.sol_block(parts, depth), line, end)
    }
}
