//! D off the CST: the tree `src/parser/d.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/d_record.rs`, for both readers.

use super::*;
use crate::parser::d_record::{typed_routine, Writer};
use crate::parser::d_tree::{imported, name, routine_name, values, Expr, Node, Routine, Try, Type};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_d(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.d_children_items(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn d_expression(&self, id: u32, depth: u32) -> Expr {
        if !matches!(
            self.kind(id),
            "assignment" | "pair" | "binary" | "conditional" | "update" | "declaration" | "function_definition" | "member" | "instance"
                | "call" | "element_reference" | "function_type_expression"
        ) {
            return self.d_operand(id, depth);
        }
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "pair" | "binary" | "conditional" | "update" | "declaration" | "function_definition" | "member" | "instance"
                | "call" | "element_reference" | "function_type_expression"
        ) {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            chain.push(at);
            at = first;
        }
        let mut left = self.d_operand(at, depth);
        for at in chain.into_iter().rev() {
            left = self.d_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn d_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let first = self.node(id).first_child;
        let second = self.node(first).next_sibling;
        if second == NONE {
            return left;
        }
        let mut last = second;
        let mut cur = self.node(second).next_sibling;
        let has_two = cur != NONE;
        while cur != NONE {
            last = cur;
            cur = self.node(cur).next_sibling;
        }
        match self.kind(id) {
            "assignment" if has_two => Expr::assign(self.text(second), left, self.d_nested(last, depth)),
            "pair" if has_two => Expr::pair(left, self.d_nested(last, depth)),
            "binary" if has_two => Expr::infix(left, self.d_nested(last, depth)),
            "conditional" => {
                let mut first_side = None;
                let mut second_side = None;
                let mut count = 0u32;
                let mut c = second;
                while c != NONE {
                    if self.d_is_value(c) {
                        count += 1;
                        if count == 1 {
                            first_side = Some(self.d_nested(c, depth));
                        } else if count == 2 {
                            second_side = Some(self.d_nested(c, depth));
                        }
                    }
                    c = self.node(c).next_sibling;
                }
                if count == 2 {
                    Expr::choice(left, first_side.unwrap(), second_side.unwrap())
                } else {
                    left
                }
            }
            "update" => left.marked(self.text(last), line, end),
            "declaration" => Expr::typed(left, self.text(last), end),
            "function_definition" => {
                let returns = left.path();
                typed_routine(self.d_routine(last, line, end, depth), returns)
            }
            "member" if has_two => Expr::member(left, self.text(last), self.line(last)),
            "instance" => {
                let args = if self.kind(last) == "template_arguments" {
                    self.d_children_items(last, depth)
                } else if self.d_is_value(last) {
                    vec![self.d_nested(last, depth)]
                } else {
                    Vec::new()
                };
                Expr::new(Node::Instance(Box::new(left), args), line, end)
            }
            "call" => Expr::call(left, self.d_children_items(last, depth), end),
            "element_reference" => Expr::new(Node::Index(Box::new(left), self.d_children_items(last, depth)), line, end),
            "function_type_expression" => Expr::nothing(line, end),
            _ => left,
        }
    }

    fn d_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.d_expression(id, depth + 1)
    }

    /// The values and the statements among `parent`'s direct children, without
    /// allocating an intermediate child-index `Vec`.
    fn d_children_items(&self, parent: u32, depth: u32) -> Vec<Expr> {
        let mut out = Vec::new();
        let mut child = self.node(parent).first_child;
        while child != NONE {
            if self.d_is_value(child) {
                out.push(self.d_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn d_is_value(&self, id: u32) -> bool {
        self.node(id).first_child != NONE || matches!(self.kind(id), "identifier" | "constant" | "declared_name" | "default_label")
    }

    fn d_find_child(&self, parent: u32, kind: &str) -> Option<u32> {
        let mut child = self.node(parent).first_child;
        while child != NONE {
            if self.kind(child) == kind {
                return Some(child);
            }
            child = self.node(child).next_sibling;
        }
        None
    }

    /// The items of the first child bracket `kind` under `parent`.
    fn d_inside_child(&self, parent: u32, kind: &str, depth: u32) -> Vec<Expr> {
        self.d_find_child(parent, kind).map_or_else(Vec::new, |found| self.d_children_items(found, depth))
    }

    /// The items of the head under `parent`, with those between each `;` apart.
    fn d_head_child(&self, parent: u32, depth: u32) -> Vec<Vec<Expr>> {
        let Some(head) = self.d_find_child(parent, "head") else {
            return vec![Vec::new()];
        };
        let mut groups = vec![Vec::new()];
        let mut child = self.node(head).first_child;
        while child != NONE {
            if self.kind(child) == ";" {
                groups.push(Vec::new());
            } else if self.d_is_value(child) {
                groups.last_mut().expect("there is a first group").push(self.d_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        groups
    }

    fn d_test_child(&self, parent: u32, depth: u32) -> Expr {
        let head = self.d_find_child(parent, "head");
        let line = head.map_or(1, |h| self.line(h));
        let end = head.map_or(line, |h| self.end_line(h));
        let items = head.map_or_else(Vec::new, |h| self.d_children_items(h, depth));
        Expr::list(items, false, line, end)
    }

    /// The statement that a clause holds: the last non-clause child after the
    /// leading keyword child of `parent`, if there is one.
    fn d_body_child(&self, parent: u32, depth: u32) -> Expr {
        let first = self.node(parent).first_child;
        let line = if first != NONE { self.line(first) } else { 1 };
        let mut found = NONE;
        let mut child = if first != NONE { self.node(first).next_sibling } else { NONE };
        while child != NONE {
            if self.node(child).first_child != NONE
                && !matches!(self.kind(child), "head" | "case_label" | "default_label" | "else_clause" | "catch_clause" | "finally_clause")
            {
                found = child;
            }
            child = self.node(child).next_sibling;
        }
        if found != NONE { self.d_nested(found, depth) } else { Expr::nothing(line, line) }
    }

    /// `if (a) b; else if (c) d; else e;`, also with `version` and `debug`.
    fn d_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let test = match self.kind(at) {
                "if_statement" => self.d_test_child(at, depth),
                _ => Expr::nothing(self.line(at), self.line(at)),
            };
            arms.push((Some(test), self.d_body_child(at, depth)));
            let Some(other) = self.d_find_child(at, "else_clause") else { break };
            let first = self.node(other).first_child;
            let mut next_node = NONE;
            let mut cur = if first != NONE { self.node(first).next_sibling } else { NONE };
            while cur != NONE {
                if self.kind(cur) != "attribute" {
                    next_node = cur;
                    break;
                }
                cur = self.node(cur).next_sibling;
            }
            if next_node != NONE && matches!(self.kind(next_node), "if_statement" | "conditional_statement") {
                at = next_node;
            } else {
                arms.push((None, self.d_body_child(other, depth)));
                break;
            }
        }
        Node::Branch(arms)
    }

    fn d_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        match self.kind(id) {
            "identifier" => return Expr::new(name(self.text(id)), line, end),
            "declared_name" => return Expr::declared(self.text(id), line),
            "parenthesized_expression" => return Expr::list(self.d_children_items(id, depth), false, line, end),
            "expression_statement" => return Expr::list(self.d_children_items(id, depth), true, line, end),
            "array" | "fields" | "throw_expression" => return Expr::new(Node::Merge(self.d_children_items(id, depth)), line, end),
            "block" => return Expr::new(Node::Body(self.d_children_items(id, depth)), line, end),
            "case_label" | "default_label" => return Expr::new(Node::Case(self.d_children_items(id, depth)), line, end),
            "function_body" => return Expr::new(Node::Routine(Box::new(Routine { body: self.d_definition_from(id, depth), ..Routine::default() })), line, end),
            "if_statement" | "conditional_statement" => return Expr::new(self.d_branches(id, depth), line, end),
            "new_expression" => return self.d_children_items(id, depth).pop().map_or_else(|| Expr::nothing(line, end), |inner| Expr::made(inner, line)),
            "mixin_statement" => {
                let node = self.d_children_items(id, depth).pop().map_or(Node::Constant, |inner| Expr::made(inner, line).node);
                return Expr::new(node, line, end);
            }
            "return_statement" => {
                let items = self.d_children_items(id, depth);
                let node = if items.is_empty() {
                    Node::Return(None)
                } else {
                    let at = items[0].line;
                    Node::Return(Some(Box::new(Expr::list(items, false, at, end))))
                };
                return Expr::new(node, line, end);
            }
            "unary" => {
                let first = self.node(id).first_child;
                let op = if first != NONE { self.text(first) } else { &b""[..] };
                return self.d_children_items(id, depth).pop().map_or_else(|| Expr::nothing(line, end), |inner| inner.marked(op, line, end));
            }
            "signature" => return self.d_routine(id, line, end, depth),
            _ if self.node(id).first_child == NONE => return Expr::new(Node::Constant, line, end),
            _ => {}
        }
        let node = match self.kind(id) {
            "nested_class" => {
                let mut bases = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if !matches!(self.kind(child), "call_arguments" | "block") && self.d_is_value(child) {
                        bases.push(self.d_nested(child, depth));
                    }
                    child = self.node(child).next_sibling;
                }
                Expr::nested(self.d_inside_child(id, "call_arguments", depth), bases, self.d_inside_child(id, "block", depth), line, end)
            }
            "lambda" => {
                let given = self.d_find_child(id, "parameter_name").map(|name| Expr::declared(self.text(name), line));
                let params = given.map_or_else(|| self.d_inside_child(id, "lambda_parameters", depth), |name| vec![name]);
                Node::Routine(Box::new(Routine { params, body: self.d_definition_child(id, depth), ..Routine::default() }))
            }
            "import_declaration" => {
                let first = self.node(id).first_child;
                let word = if first != NONE { self.text(first) } else { &b""[..] };
                let mut modules = Vec::new();
                let mut names = None;
                let mut after_colon = false;
                let mut child = first;
                while child != NONE {
                    if self.kind(child) == ":" {
                        after_colon = true;
                        names = Some(Vec::new());
                    } else if self.d_is_value(child) {
                        let expr = self.d_nested(child, depth);
                        if after_colon {
                            if let Some(ref mut list) = names {
                                list.push(expr);
                            }
                        } else {
                            modules.push(expr);
                        }
                    }
                    child = self.node(child).next_sibling;
                }
                imported(word, &modules, names.as_deref())
            }
            "aggregate_definition" => {
                let mut of = self.d_header(id, depth);
                of.body = self.d_inside_child(id, "block", depth);
                Node::Type(Box::new(of))
            }
            "enum_definition" => {
                let mut of = self.d_header(id, depth);
                of.body = values(self.d_inside_child(id, "members", depth));
                Node::Type(Box::new(of))
            }
            "while_statement" => Node::While(Box::new(self.d_test_child(id, depth)), Box::new(self.d_body_child(id, depth))),
            "do_statement" => Expr::repeated(self.d_body_child(id, depth), self.d_find_child(id, "head").map(|_| self.d_test_child(id, depth)), line),
            "for_statement" => Expr::counted(self.d_head_child(id, depth), self.d_body_child(id, depth), line),
            "foreach_statement" => {
                let head = self.d_head_child(id, depth);
                let targets = head.first().map_or(0, Vec::len);
                Expr::walked(head.into_iter().flatten().collect(), targets, self.d_body_child(id, depth), line)
            }
            "switch_statement" => Expr::switched(self.d_test_child(id, depth), self.d_body_child(id, depth), line, end),
            "with_statement" => {
                let of = Expr::new(Node::Merge(vec![self.d_test_child(id, depth)]), line, line);
                Node::Body(vec![of, self.d_body_child(id, depth)])
            }
            "try_statement" => self.d_attempt(id, depth),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn d_attempt(&self, parent: u32, depth: u32) -> Node {
        let mut found = Try { body: self.d_body_child(parent, depth), handlers: Vec::new(), last: None };
        let mut child = self.node(parent).first_child;
        while child != NONE {
            match self.kind(child) {
                "catch_clause" => {
                    let mut names = Vec::new();
                    self.d_inside_child(child, "head", depth).iter().for_each(|item| item.names(&mut names));
                    found.handlers.push((names.pop(), self.d_body_child(child, depth)));
                }
                "finally_clause" => {
                    found.last = Some(self.d_body_child(child, depth));
                }
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
        Node::Try(Box::new(found))
    }

    /// The name and the bases of a type.
    fn d_header(&self, parent: u32, depth: u32) -> Type {
        let mut name = None;
        let mut bases = Vec::new();
        let mut child = self.node(parent).first_child;
        while child != NONE {
            match self.kind(child) {
                "declared_name" if name.is_none() => name = Some(routine_name(self.text(child))),
                "bases" => bases.extend(self.d_children_items(child, depth)),
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
        Type { name, bases, body: Vec::new() }
    }

    /// `parent` holds the name of a function and what follows it.
    fn d_routine(&self, parent: u32, line: u32, end: u32, depth: u32) -> Expr {
        let first = self.node(parent).first_child;
        let mut found = Routine {
            name: (first != NONE).then(|| routine_name(self.text(first))),
            ..Routine::default()
        };
        let mut def_node = NONE;
        let mut child = first;
        while child != NONE {
            match self.kind(child) {
                "parameters" => found.params = self.d_children_items(child, depth),
                "contract" => {
                    found.body.extend(self.d_inside_child(child, "head", depth));
                    found.body.extend(self.d_inside_child(child, "checks", depth));
                }
                "block" | "function_body" | "result" if def_node == NONE => def_node = child,
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
        if def_node != NONE {
            found.body.extend(self.d_definition_from(def_node, depth));
        }
        Expr::new(Node::Routine(Box::new(found)), line, end)
    }

    /// The statements of a function, or the one value it hands on.
    fn d_definition_child(&self, parent: u32, depth: u32) -> Vec<Expr> {
        let mut child = self.node(parent).first_child;
        while child != NONE {
            if matches!(self.kind(child), "block" | "function_body" | "result") {
                return self.d_definition_from(child, depth);
            }
            child = self.node(child).next_sibling;
        }
        Vec::new()
    }

    fn d_definition_from(&self, id: u32, depth: u32) -> Vec<Expr> {
        let (line, end) = (self.line(id), self.end_line(id));
        let node = match self.kind(id) {
            "result" => Node::Return(self.d_children_items(id, depth).pop().map(Box::new)),
            _ => Node::Body(self.d_children_items(id, depth)),
        };
        vec![Expr::new(node, line, end)]
    }
}
