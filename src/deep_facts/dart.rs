//! Dart off the CST: the tree `src/parser/dart.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/dart_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{name, Expr, Node, Try};
use crate::parser::dart_record::Writer;
use crate::parser::dart_tree::{
    alias, annotation, assign, call, cascade, closure, collected, declared, directive, handler, header, interpolated, item, kind, label, looped,
    matched, member, reference, routine, switched, thrown, typed, Code, Step,
};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_dart(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.dart_items_of(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn dart_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "pair" | "binary" | "conditional" | "update" | "member" | "call" | "index" | "cascade_expression" | "object_pattern"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.dart_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.dart_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn dart_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let op = self.text(rest[0]);
        let inner = || self.dart_items_of(last, depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => assign(op, left, self.dart_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.dart_nested(last, depth)),
            "binary" if rest.len() > 1 && self.kind(rest[0]) == "match_operator" => matched(op, left, self.dart_nested(last, depth)),
            "binary" if rest.len() > 1 => Expr::infix(left, self.dart_nested(last, depth)),
            "conditional" => match self.dart_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "update" => left.marked(self.text(last), line, end),
            "member" if rest.len() > 1 => member(left, self.text(last), self.line(last)),
            "call" => call(left, inner(), end),
            "index" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            "object_pattern" => Expr::new(Node::Merge(inner()), line, end),
            "cascade_expression" => self.dart_section(left, &self.children(last), end, depth),
            _ => left,
        }
    }

    /// `..a.b(c)[d] = e`
    fn dart_section(&self, base: Expr, parts: &[u32], end: u32, depth: u32) -> Expr {
        let mut steps = Vec::new();
        let mut value = None;
        for (at, part) in parts.iter().copied().enumerate() {
            let inner = || self.dart_items_of(part, depth);
            steps.push(match self.kind(part) {
                "implied_member" => {
                    let word = self.text(part).rsplit(|byte| *byte == b'.').next().unwrap_or_default();
                    Step::Member(word.trim_ascii().to_vec(), self.line(part))
                }
                "identifier" => Step::Member(self.text(part).to_vec(), self.line(part)),
                "call_arguments" => Step::Call(inner(), self.end_line(part)),
                "index_arguments" => Step::Index(inner(), self.end_line(part)),
                "assignment_operator" => {
                    value = parts.get(at + 1).map(|value| (self.text(part), self.dart_nested(*value, depth)));
                    break;
                }
                _ => continue,
            });
        }
        cascade(base, steps, value, end)
    }

    fn dart_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.dart_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them. What `{a, b}` holds among parameters is one of them.
    fn dart_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        for part in parts.iter().copied().filter(|part| self.dart_is_value(*part)) {
            if self.kind(part) == "optional_parameters" && depth < MAX_DEPTH {
                self.dart_push_children(part, depth + 1, &mut items);
            } else {
                items.push(self.dart_nested(part, depth));
            }
        }
        items
    }

    /// Direct-child version of `dart_items` that walks `first_child`/`next_sibling`
    /// without allocating an intermediate `Vec<u32>`.
    fn dart_items_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        self.dart_push_children(id, depth, &mut items);
        items
    }

    fn dart_push_children(&self, id: u32, depth: u32, items: &mut Vec<Expr>) {
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.dart_is_value(child) {
                if self.kind(child) == "optional_parameters" && depth < MAX_DEPTH {
                    self.dart_push_children(child, depth + 1, items);
                } else {
                    items.push(self.dart_nested(child, depth));
                }
            }
            child = self.node(child).next_sibling;
        }
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn dart_is_value(&self, id: u32) -> bool {
        self.node(id).first_child != NONE
            || matches!(self.kind(id), "identifier" | "key" | "constant" | "declared_name")
            || (self.kind(id) == "modifier" && self.text(id).starts_with(b"typedef"))
    }

    fn dart_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`, if it is there.
    fn dart_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.dart_find(parts, kind).map(|found| self.dart_items_of(found, depth))
    }

    /// The last of `parts` if it is a value.
    fn dart_last(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.dart_items(parts, depth).pop()
    }

    /// What an `if` or its like tests.
    fn dart_test(&self, parts: &[u32], depth: u32) -> Expr {
        let head = self.dart_find(parts, "head");
        let (line, end) = head.map_or((1, 1), |head| (self.line(head), self.end_line(head)));
        Expr::list(self.dart_inside(parts, "head", depth).unwrap_or_default(), false, line, end)
    }

    /// The statement that a clause holds: the last of `parts`, if it is one.
    fn dart_body(&self, parts: &[u32], depth: u32) -> Expr {
        let found = parts.iter().skip(1).rfind(|part| {
            !matches!(self.kind(**part), "head" | "annotation" | "case_label" | "default_label" | "else_clause") && self.dart_is_value(**part)
        });
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.dart_nested(*body, depth))
    }

    /// The block among `parts`.
    fn dart_block(&self, parts: &[u32], depth: u32) -> Expr {
        let block = self.dart_find(parts, "block");
        let (line, end) = block.map_or((1, 1), |block| (self.line(block), self.end_line(block)));
        Expr::body(self.dart_inside(parts, "block", depth).unwrap_or_default(), line, end)
    }

    /// `if (a) b; else if (c) d; else e;`
    fn dart_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            arms.push((Some(self.dart_test(&parts, depth)), self.dart_body(&parts, depth)));
            let Some(other) = self.dart_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match other.get(1).copied() {
                Some(next) if self.kind(next) == "if_statement" => at = next,
                _ => {
                    arms.push((None, self.dart_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    /// The parts of the head of a `for`, and whether there is an `in`.
    fn dart_head(&self, parts: &[u32], depth: u32) -> (bool, Vec<Vec<Expr>>) {
        let head = self.dart_find(parts, "head").map_or_else(Vec::new, |head| self.children(head));
        let split = |part: &u32| matches!(self.kind(*part), ":" | "line_end");
        let walks = head.iter().any(|part| self.kind(*part) == ":");
        (walks, head.split(split).map(|part| self.dart_items(part, depth)).collect())
    }

    /// `if (a) b else c` in a list
    fn dart_chosen(&self, parts: &[u32], depth: u32) -> Node {
        let word = parts.iter().position(|part| self.kind(*part) == "else").unwrap_or(parts.len());
        let (first, other) = parts.split_at(word);
        let mut arms = vec![(Some(self.dart_test(first, depth)), self.dart_body(first, depth))];
        if !other.is_empty() {
            arms.push((None, self.dart_body(other, depth)));
        }
        Node::Branch(arms)
    }

    /// What a function does: a block, or the value after `=>`.
    fn dart_code(&self, parts: &[u32], block: &str, depth: u32) -> Option<Code> {
        let Some(arrow) = parts.iter().position(|part| self.kind(*part) == "=>") else {
            return self.dart_inside(parts, block, depth).map(Code::Block);
        };
        let other = self.text(parts[arrow]) == b"=";
        self.dart_last(&parts[arrow + 1..], depth).map(|value| if other { Code::Other(value) } else { Code::Value(value) })
    }

    fn dart_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let node_kind = self.kind(id);
        match node_kind {
            "identifier" => return Expr::new(name(self.text(id)), line, end),
            "key" | "declared_name" => return declared(self.text(id), line),
            "constant" => return Expr::new(Node::Constant, line, end),
            "import_directive" | "part_directive" | "library_directive" => return Expr::new(directive(self.text(id)), line, end),
            "modifier" => return Expr::new(alias(self.text(id), line).unwrap_or(Node::Constant), line, end),
            _ => {}
        }
        let parts = self.children(id);
        let items = || self.dart_items(&parts, depth);
        let inside = |kind: &str| self.dart_inside(&parts, kind, depth);
        let word = |kind: &str| self.dart_find(&parts, kind).map(|word| self.text(word));
        let first = parts.first().map_or(&b""[..], |first| self.text(*first));
        let node = match node_kind {
            "unary" => return items().pop().map_or_else(|| Expr::nothing(line, end), |inner| inner.marked(first, line, end)),
            "declaration" => {
                let name = parts.last().map_or(id, |name| *name);
                return typed(first, self.text(name), line, self.line(name));
            }
            "function_declaration" => {
                let (of, name) = (word("type").unwrap_or_default(), word("function_name").unwrap_or_default());
                let params = inside("parameters").unwrap_or_default();
                return routine(of, name, params, inside("initializers").unwrap_or_default(), self.dart_code(&parts, "block", depth), line, end);
            }
            "enum_constant" => return item(first, word("identifier"), inside("call_arguments"), line, end),
            "function_expression" => {
                let params = inside("parameters").unwrap_or_default();
                return closure(params, self.dart_code(&parts, "closure", depth), line, end);
            }
            "strings" => Node::Merge(self.dart_pieces(&parts, depth)),
            "switch_statement" => return switched(self.dart_test(&parts, depth), inside("block").unwrap_or_default(), line, end),
            "switch_expression" => {
                let cases = self.dart_find(&parts, "cases").map_or_else(Vec::new, |cases| self.children(cases));
                return switched(self.dart_test(&parts, depth), self.dart_cases(&cases, depth), line, end);
            }
            "throw_expression" => return thrown(self.dart_last(&parts, depth), line, end),
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "expression_statement" | "variable_declaration" => return Expr::list(items(), true, line, end),
            "list" | "table" | "yield_statement" => Node::Merge(items()),
            "collection_if" => self.dart_chosen(&parts, depth),
            "collection_for" => {
                let (walks, head) = self.dart_head(&parts, depth);
                collected(walks, head, self.dart_body(&parts, depth), line)
            }
            "annotation" => return annotation(first, inside("given_arguments"), line, end),
            "import_directive" | "part_directive" | "library_directive" => directive(self.text(id)),
            "modifier" => alias(self.text(id), line).unwrap_or(Node::Constant),
            "class_declaration" | "mixin_declaration" | "enum_declaration" | "extension_declaration" => {
                let bases = parts.iter().filter(|part| self.kind(**part) == "bases").flat_map(|bases| self.children(*bases));
                let bases = bases.filter(|base| self.kind(*base) == "type").map(|base| kind(self.text(base), self.line(base)));
                header(word("declared_name"), inside("parameters"), bases.collect(), inside("class_body").unwrap_or_default(), line)
            }
            "block" => Node::Body(items()),
            "if_statement" => self.dart_branches(id, depth),
            "while_statement" => Node::While(Box::new(self.dart_test(&parts, depth)), Box::new(self.dart_body(&parts, depth))),
            "do_statement" => {
                let test = self.dart_find(&parts, "head").map(|_| self.dart_test(&parts, depth));
                Expr::repeated(self.dart_body(&parts, depth), test, line)
            }
            "for_statement" => {
                let (walks, head) = self.dart_head(&parts, depth);
                looped(walks, head, self.dart_body(&parts, depth), line)
            }
            "case_label" | "default_label" => return label(self.dart_last(&parts, depth), line, end),
            "try_statement" => self.dart_attempt(&parts, depth),
            "return_statement" => Node::Return(self.dart_last(&parts, depth).map(Box::new)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `{ a => b, c when d => e }`, as the labels and the statements of a
    /// `switch`.
    fn dart_cases(&self, cases: &[u32], depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        for case in cases.iter().copied().filter(|case| self.kind(*case) == "switch_case") {
            let parts = self.children(case);
            let Some(test) = parts.first().copied() else { continue };
            items.push(label(Some(self.dart_nested(test, depth)), self.line(test), self.end_line(test)));
            items.extend(self.dart_last(&parts[1..], depth));
        }
        items
    }

    /// The code in strings that stand side by side.
    fn dart_pieces(&self, strings: &[u32], depth: u32) -> Vec<Expr> {
        let mut found = Vec::new();
        for part in strings.iter().flat_map(|string| self.children(*string)) {
            let (line, end) = (self.line(part), self.end_line(part));
            match self.kind(part) {
                "reference" => found.push(reference(self.text(part), line)),
                "interpolation" => found.push(interpolated(self.dart_items_of(part, depth), line, end)),
                _ => {}
            }
        }
        found
    }

    fn dart_attempt(&self, parts: &[u32], depth: u32) -> Node {
        let mut found = Try { body: self.dart_block(parts, depth), handlers: Vec::new(), last: None };
        for part in parts.iter().copied() {
            let inner = self.children(part);
            match self.kind(part) {
                "catch_clause" => {
                    let of = self.dart_find(&inner, "on").map(|of| self.text(of));
                    let names = self.dart_inside(&inner, "head", depth).unwrap_or_default();
                    found.handlers.push(handler(of, names, self.dart_block(&inner, depth)));
                }
                "finally_clause" => found.last = Some(self.dart_block(&inner, depth)),
                _ => {}
            }
        }
        Node::Try(Box::new(found))
    }
}
