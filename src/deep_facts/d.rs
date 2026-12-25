//! D off the CST: the tree `src/parser/d.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/d_record.rs`, for both readers.

use super::*;
use crate::parser::d_record::Writer;
use crate::parser::d_tree::{imported, name, routine_name, values, Expr, Node, Routine, Try, Type};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_d(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.d_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn d_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "pair" | "binary" | "conditional" | "update" | "declaration" | "function_definition" | "member" | "instance"
                | "call" | "element_reference" | "function_type_expression"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.d_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.d_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn d_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let inner = || self.d_items(&self.children(last), depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => Expr::assign(self.text(rest[0]), left, self.d_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.d_nested(last, depth)),
            "binary" if rest.len() > 1 => Expr::infix(left, self.d_nested(last, depth)),
            "conditional" => match self.d_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "update" => left.marked(self.text(last), line, end),
            "declaration" => Expr::typed(left, self.text(last), end),
            "function_definition" => self.d_routine(&self.children(last), line, end, depth),
            "member" if rest.len() > 1 => Expr::member(left, self.text(last), self.line(last)),
            "instance" => {
                let args = if self.kind(last) == "template_arguments" { inner() } else { self.d_items(&[last], depth) };
                Expr::new(Node::Instance(Box::new(left), args), line, end)
            }
            "call" => Expr::call(left, inner(), end),
            "element_reference" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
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

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn d_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.d_is_value(**part)).map(|part| self.d_nested(*part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn d_is_value(&self, id: u32) -> bool {
        matches!(self.kind(id), "identifier" | "constant" | "declared_name" | "default_label") || !self.children(id).is_empty()
    }

    fn d_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`.
    fn d_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Vec<Expr> {
        self.d_find(parts, kind).map_or_else(Vec::new, |found| self.d_items(&self.children(found), depth))
    }

    /// The items of the head, with those between each `;` apart.
    fn d_head(&self, parts: &[u32], depth: u32) -> Vec<Vec<Expr>> {
        let head = self.d_find(parts, "head").map_or_else(Vec::new, |head| self.children(head));
        head.split(|part| self.kind(*part) == ";").map(|part| self.d_items(part, depth)).collect()
    }

    fn d_test(&self, parts: &[u32], depth: u32) -> Expr {
        let line = self.d_find(parts, "head").map_or(1, |head| self.line(head));
        let end = self.d_find(parts, "head").map_or(line, |head| self.end_line(head));
        Expr::list(self.d_inside(parts, "head", depth), false, line, end)
    }

    /// The statement that a clause holds: the last of `parts`, if it is one.
    fn d_body(&self, parts: &[u32], depth: u32) -> Expr {
        let found = parts.iter().skip(1).rfind(|part| {
            !matches!(self.kind(**part), "head" | "case_label" | "default_label" | "else_clause" | "catch_clause" | "finally_clause")
                && !self.children(**part).is_empty()
        });
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.d_nested(*body, depth))
    }

    /// `if (a) b; else if (c) d; else e;`, also with `version` and `debug`.
    fn d_branches(&self, id: u32, depth: u32) -> Node {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let parts = self.children(at);
            let test = match self.kind(at) {
                "if_statement" => self.d_test(&parts, depth),
                _ => Expr::nothing(self.line(at), self.line(at)),
            };
            arms.push((Some(test), self.d_body(&parts, depth)));
            let Some(other) = self.d_find(&parts, "else_clause").map(|other| self.children(other)) else { break };
            match other.iter().skip(1).find(|part| self.kind(**part) != "attribute").copied() {
                Some(next) if matches!(self.kind(next), "if_statement" | "conditional_statement") => at = next,
                _ => {
                    arms.push((None, self.d_body(&other, depth)));
                    break;
                }
            }
        }
        Node::Branch(arms)
    }

    fn d_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let items = || self.d_items(&parts, depth);
        let body = || self.d_body(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => name(self.text(id)),
            "declared_name" => return Expr::declared(self.text(id), line),
            "unary" => {
                let op = parts.first().map_or(&b""[..], |op| self.text(*op));
                return items().pop().map_or_else(|| Expr::nothing(line, end), |inner| inner.marked(op, line, end));
            }
            "new_expression" => return items().pop().map_or_else(|| Expr::nothing(line, end), |inner| Expr::made(inner, line)),
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "expression_statement" => return Expr::list(items(), true, line, end),
            "array" | "fields" | "throw_expression" => Node::Merge(items()),
            "nested_class" => {
                let bases = parts.iter().copied().filter(|part| !matches!(self.kind(*part), "call_arguments" | "block"));
                let bases = self.d_items(&bases.collect::<Vec<u32>>(), depth);
                Expr::nested(self.d_inside(&parts, "call_arguments", depth), bases, self.d_inside(&parts, "block", depth), line, end)
            }
            "signature" => return self.d_routine(&parts, line, end, depth),
            "lambda" => {
                let given = self.d_find(&parts, "parameter_name").map(|name| Expr::declared(self.text(name), line));
                let params = given.map_or_else(|| self.d_inside(&parts, "lambda_parameters", depth), |name| vec![name]);
                Node::Routine(Box::new(Routine { params, body: self.d_definition(&parts, depth), ..Routine::default() }))
            }
            "function_body" => Node::Routine(Box::new(Routine { body: self.d_definition(&[id], depth), ..Routine::default() })),
            "block" => Node::Body(items()),
            "import_declaration" => {
                let colon = parts.iter().position(|part| self.kind(*part) == ":");
                let names = colon.map(|colon| self.d_items(&parts[colon..], depth));
                let modules = self.d_items(&parts[..colon.unwrap_or(parts.len())], depth);
                imported(parts.first().map_or(&b""[..], |word| self.text(*word)), &modules, names.as_deref())
            }
            "aggregate_definition" => {
                let mut of = self.d_header(&parts, depth);
                of.body = self.d_inside(&parts, "block", depth);
                Node::Type(Box::new(of))
            }
            "enum_definition" => {
                let mut of = self.d_header(&parts, depth);
                of.body = values(self.d_inside(&parts, "members", depth));
                Node::Type(Box::new(of))
            }
            "mixin_statement" => items().pop().map_or(Node::Constant, |inner| Expr::made(inner, line).node),
            "if_statement" | "conditional_statement" => self.d_branches(id, depth),
            "while_statement" => Node::While(Box::new(self.d_test(&parts, depth)), Box::new(body())),
            "do_statement" => Expr::repeated(body(), self.d_find(&parts, "head").map(|_| self.d_test(&parts, depth)), line),
            "for_statement" => Expr::counted(self.d_head(&parts, depth), body(), line),
            "foreach_statement" => {
                let head = self.d_head(&parts, depth);
                let targets = head.first().map_or(0, Vec::len);
                Expr::walked(head.into_iter().flatten().collect(), targets, body(), line)
            }
            "switch_statement" => Expr::switched(self.d_test(&parts, depth), body(), line, end),
            "with_statement" => {
                let of = Expr::new(Node::Merge(vec![self.d_test(&parts, depth)]), line, line);
                Node::Body(vec![of, body()])
            }
            "case_label" | "default_label" => Node::Case(items()),
            "try_statement" => self.d_attempt(&parts, depth),
            "return_statement" => match items() {
                items if items.is_empty() => Node::Return(None),
                items => {
                    let at = items[0].line;
                    Node::Return(Some(Box::new(Expr::list(items, false, at, end))))
                }
            },
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn d_attempt(&self, parts: &[u32], depth: u32) -> Node {
        let mut found = Try { body: self.d_body(parts, depth), handlers: Vec::new(), last: None };
        for part in parts.iter().copied() {
            let inner = self.children(part);
            match self.kind(part) {
                "catch_clause" => {
                    let mut names = Vec::new();
                    self.d_inside(&inner, "head", depth).iter().for_each(|item| item.names(&mut names));
                    found.handlers.push((names.pop(), self.d_body(&inner, depth)));
                }
                "finally_clause" => found.last = Some(self.d_body(&inner, depth)),
                _ => {}
            }
        }
        Node::Try(Box::new(found))
    }

    /// The name and the bases of a type.
    fn d_header(&self, parts: &[u32], depth: u32) -> Type {
        let name = self.d_find(parts, "declared_name").map(|name| routine_name(self.text(name)));
        let bases = parts.iter().filter(|part| self.kind(**part) == "bases");
        Type { name, bases: bases.flat_map(|bases| self.d_items(&self.children(*bases), depth)).collect(), body: Vec::new() }
    }

    /// `parts` are the name of a function and what follows it.
    fn d_routine(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let mut found = Routine { name: parts.first().map(|name| routine_name(self.text(*name))), ..Routine::default() };
        for part in parts.iter().copied() {
            match self.kind(part) {
                "parameters" => found.params = self.d_items(&self.children(part), depth),
                "contract" => {
                    let inner = self.children(part);
                    found.body.extend(self.d_inside(&inner, "head", depth));
                    found.body.extend(self.d_inside(&inner, "checks", depth));
                }
                _ => {}
            }
        }
        found.body.extend(self.d_definition(parts, depth));
        Expr::new(Node::Routine(Box::new(found)), line, end)
    }

    /// The statements of a function, or the one value it hands on.
    fn d_definition(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let Some(id) = parts.iter().copied().find(|part| matches!(self.kind(*part), "block" | "function_body" | "result")) else {
            return Vec::new();
        };
        let (line, end, inner) = (self.line(id), self.end_line(id), self.children(id));
        let node = match self.kind(id) {
            "result" => Node::Return(self.d_items(&inner, depth).pop().map(Box::new)),
            _ => Node::Body(self.d_items(&inner, depth)),
        };
        vec![Expr::new(node, line, end)]
    }
}
