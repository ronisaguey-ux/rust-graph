//! Groovy off the CST: the tree `src/parser/groovy.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/groovy_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{name, Expr, Node, Routine, Try, Type};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::groovy_record::Writer;
use crate::parser::groovy_tree::{
    annotation, bare, checked, closure, commanded, created, import, interpolated, item, kind, marked, reference, text_of, trailed,
};

impl Walker<'_> {
    pub(crate) fn run_groovy(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.g_children_items(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn g_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "pair" | "binary" | "conditional" | "update" | "member" | "call" | "index" | "linked_call"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.g_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.g_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn g_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let inner = || self.g_children_items(last, depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => Expr::assign(self.text(rest[0]), left, self.g_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.g_nested(last, depth)),
            "binary" if rest.len() > 1 => Expr::infix(left, self.g_nested(last, depth)),
            "conditional" => match self.g_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "update" => marked(left, self.text(last), line, end),
            "member" if rest.len() > 1 => match self.kind(last) {
                "identifier" => Expr::member(left, bare(self.text(last)), self.line(last)),
                "command" => self.g_command(Some(left), &self.children(last), depth),
                "gstring" => Expr::infix(left, self.g_nested(last, depth)),
                _ => left,
            },
            "call" if matches!(self.kind(last), "closure" | "closure_with_parameters") => trailed(left, self.g_nested(last, depth)),
            "call" => Expr::call(left, inner(), end),
            "index" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            "linked_call" => self.g_command(Some(left), &self.children(last), depth),
            _ => left,
        }
    }

    fn g_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.g_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn g_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.g_is_value(**part)).map(|part| self.g_nested(*part, depth)).collect()
    }

    #[inline]
    fn g_has_children(&self, id: u32) -> bool {
        self.node(id).first_child != NONE
    }

    /// Direct child values of `parent` without allocating an intermediate child list.
    fn g_children_items(&self, parent: u32, depth: u32) -> Vec<Expr> {
        let mut out = Vec::new();
        let mut child = self.node(parent).first_child;
        while child != NONE {
            if self.g_is_value(child) {
                out.push(self.g_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn g_is_value(&self, id: u32) -> bool {
        matches!(self.kind(id), "identifier" | "key" | "constant" | "string" | "declared_name") || self.g_has_children(id)
    }

    fn g_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`, if it is there.
    fn g_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.g_find(parts, kind).map(|found| self.g_children_items(found, depth))
    }

    /// What an `if` or its like tests.
    fn g_test(&self, parts: &[u32], depth: u32) -> Expr {
        let head = self.g_find(parts, "head");
        let (line, end) = head.map_or((1, 1), |head| (self.line(head), self.end_line(head)));
        Expr::list(self.g_inside(parts, "head", depth).unwrap_or_default(), false, line, end)
    }

    /// The statement that a clause holds: the last of `parts`, if it is one.
    fn g_body(&self, parts: &[u32], depth: u32) -> Expr {
        let found = parts.iter().skip(1).rfind(|part| {
            !matches!(self.kind(**part), "head" | "annotation" | "case_label" | "default_label" | "else_clause" | "catch_clause" | "finally_clause")
                && self.g_has_children(**part)
        });
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.g_nested(*body, depth))
    }

    /// `if (a) b; else if (c) d; else e;`
    fn g_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            arms.push((Some(self.g_test(&parts, depth)), self.g_body(&parts, depth)));
            let Some(other) = self.g_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match other.get(1).copied() {
                Some(next) if self.kind(next) == "if_statement" => at = next,
                _ => {
                    arms.push((None, self.g_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    /// `for (a in b) c`, `for (a; b; c) d`
    fn g_loop(&self, parts: &[u32], line: u32, depth: u32) -> Node {
        let head = self.g_find(parts, "head").map_or_else(Vec::new, |head| self.children(head));
        let split = |part: &u32| matches!(self.kind(*part), ":" | "line_end");
        let items: Vec<Vec<Expr>> = head.split(split).map(|part| self.g_items(part, depth)).collect();
        let body = self.g_body(parts, depth);
        match head.iter().find(|part| split(part)) {
            Some(first) if self.kind(*first) == ":" => {
                let targets = items[0].len();
                Expr::walked(items.into_iter().flatten().collect(), targets, body, line)
            }
            _ => Expr::counted(items, body, line),
        }
    }

    fn g_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let node_kind = self.kind(id);
        match node_kind {
            "identifier" => return Expr::new(name(bare(self.text(id))), line, end),
            "key" | "declared_name" => return Expr::declared(bare(self.text(id)), line),
            "constant" | "string" | "package_declaration" => return Expr::new(Node::Constant, line, end),
            "import_declaration" => return Expr::new(import(self.text(id)), line, end),
            _ => {}
        }
        let parts = self.children(id);
        let items = || self.g_items(&parts, depth);
        let body = || self.g_body(&parts, depth);
        let inside = |kind: &str| self.g_inside(&parts, kind, depth);
        let first = parts.first().map_or(&b""[..], |first| self.text(*first));
        let node = match node_kind {
            "unary" => return items().pop().map_or_else(|| Expr::nothing(line, end), |inner| marked(inner, first, line, end)),
            "declaration" => {
                let name = parts.last().map_or(id, |name| *name);
                return Expr::typed(kind(first, line), self.text(name), self.line(name));
            }
            "method_declaration" => self.g_routine(&parts, depth),
            "enum_constant" => return item(inside("call_arguments").unwrap_or_default(), inside("class_body"), line, end),
            "command" => return self.g_command(None, &parts, depth),
            "creation" => match inside("list") {
                Some(items) => Node::Merge(items),
                None => {
                    let of = self.g_find(&parts, "type").map_or(&b""[..], |of| self.text(of));
                    return created(of, inside("call_arguments"), inside("class_body"), line, end);
                }
            },
            "lambda" | "closure" | "closure_with_parameters" => {
                let arrow = parts.iter().position(|part| self.kind(*part) == "->");
                let (given, rest) = parts.split_at(arrow.unwrap_or(0));
                let params = match self.g_find(given, "parameter_name") {
                    Some(name) => vec![Expr::declared(self.text(name), line)],
                    None => self.g_inside(given, "parameters", depth).unwrap_or_else(|| self.g_items(given, depth)),
                };
                return closure(params, self.g_items(rest, depth), line, end);
            }
            "gstring" => Node::Merge(self.g_pieces(&parts, depth)),
            "switch_statement" => {
                let at = self.g_find(&parts, "block").map_or((line, line), |block| (self.line(block), self.end_line(block)));
                let body = Expr::body(inside("block").unwrap_or_default(), at.0, at.1);
                Expr::switched(self.g_test(&parts, depth), body, line, end)
            }
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "expression_statement" => return Expr::list(items(), true, line, end),
            "list" => Node::Merge(items()),
            "annotation" => return annotation(first, inside("given_arguments"), line, end),
            "class_declaration" => {
                let name = self.g_find(&parts, "declared_name").map(|name| text_of(self.text(name)));
                let bases = parts.iter().filter(|part| self.kind(**part) == "bases").flat_map(|bases| self.children(*bases));
                let bases = bases.filter(|base| self.kind(*base) == "type").map(|base| kind(self.text(base), self.line(base)));
                Node::Type(Box::new(Type { name, bases: bases.collect(), body: inside("class_body").unwrap_or_default() }))
            }
            "block" => Node::Body(items()),
            "if_statement" => self.g_branches(id, depth),
            "while_statement" => Node::While(Box::new(self.g_test(&parts, depth)), Box::new(body())),
            "do_statement" => Expr::repeated(body(), self.g_find(&parts, "head").map(|_| self.g_test(&parts, depth)), line),
            "for_statement" => self.g_loop(&parts, line, depth),
            "synchronized_statement" => {
                let of = Expr::new(Node::Merge(vec![self.g_test(&parts, depth)]), line, line);
                Node::Body(vec![of, body()])
            }
            "case_label" | "default_label" => Node::Case(items()),
            "try_statement" => {
                let node = self.g_attempt(&parts, depth);
                match inside("head") {
                    Some(mut opened) if !opened.is_empty() => {
                        opened.push(Expr::new(node, line, end));
                        Node::Body(opened)
                    }
                    _ => node,
                }
            }
            "return_statement" => match items() {
                items if items.is_empty() => Node::Return(None),
                items => {
                    let at = items[0].line;
                    Node::Return(Some(Box::new(Expr::list(items, false, at, end))))
                }
            },
            "throw_statement" | "assert_statement" => checked(items(), line, end),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `a b, c d e`: `parts` are the first name, its arguments and what is
    /// called on that. `left` is what stands before the name.
    fn g_command(&self, left: Option<Expr>, parts: &[u32], depth: u32) -> Expr {
        let Some((word, rest)) = parts.split_first() else { return Expr::nothing(1, 1) };
        let (at, word) = (self.line(*word), self.text(*word));
        let mut left = left.map_or_else(|| Expr::new(name(word), at, at), |left| Expr::member(left, word, at));
        for part in rest.iter().copied() {
            let (inner, end) = (self.children(part), self.end_line(part));
            left = match self.kind(part) {
                "command_arguments" => commanded(left, self.g_items(&inner, depth), end),
                "call_arguments" => Expr::call(left, self.g_items(&inner, depth), end),
                "closure" | "closure_with_parameters" => trailed(left, self.g_nested(part, depth)),
                "command_link" => self.g_command(Some(left), &inner, depth),
                _ => left,
            };
        }
        left
    }

    /// The code in a string.
    fn g_pieces(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let piece = |part: &u32| match self.kind(*part) {
            "reference" => Some(reference(self.text(*part), self.line(*part))),
            "interpolation" => Some(interpolated(self.g_children_items(*part, depth), self.line(*part), self.end_line(*part))),
            _ => None,
        };
        parts.iter().filter_map(piece).collect()
    }

    fn g_attempt(&self, parts: &[u32], depth: u32) -> Node {
        let mut found = Try { body: self.g_body(parts, depth), handlers: Vec::new(), last: None };
        for part in parts.iter().copied() {
            let inner = self.children(part);
            match self.kind(part) {
                "catch_clause" => {
                    let mut names = Vec::new();
                    self.g_inside(&inner, "head", depth).unwrap_or_default().iter().for_each(|item| item.names(&mut names));
                    found.handlers.push((names.pop(), self.g_body(&inner, depth)));
                }
                "finally_clause" => found.last = Some(self.g_body(&inner, depth)),
                _ => {}
            }
        }
        Node::Try(Box::new(found))
    }

    /// `void f(int a) { ... }`
    fn g_routine(&self, parts: &[u32], depth: u32) -> Node {
        let name = self.g_find(parts, "method_name").map(|name| text_of(self.text(name)));
        let body = self.g_find(parts, "block").map(|block| self.g_nested(block, depth));
        let silent = self.g_find(parts, "type").is_some_and(|of| self.text(of) == b"void");
        let params = self.g_inside(parts, "parameters", depth).unwrap_or_default();
        Node::Routine(Box::new(Routine { name, params, body: body.into_iter().collect(), silent }))
    }
}
