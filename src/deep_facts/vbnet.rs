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
            let items = self.vb_lines(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn vb_is_value(&self, id: u32) -> bool {
        matches!(
            self.kind(id),
            "identifier" | "constant" | "string" | "assignment" | "named_argument" | "typed" | "binary" | "unary" | "type_test"
                | "nullable" | "member" | "call" | "generic" | "array_type" | "command_call" | "with_member"
                | "parenthesized_expression" | "array" | "members" | "new_expression" | "lambda" | "query"
        )
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn vb_expression(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "named_argument" | "typed" | "binary" | "type_test" | "nullable" | "member" | "call" | "generic"
                | "array_type" | "command_call"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.vb_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.vb_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn vb_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let right = || self.vb_expression(last, depth + 1);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => Expr::assign(left, right(), self.kind(rest[0]) == "update_operator"),
            "named_argument" if rest.len() > 1 => Expr::new(Node::Named(Box::new(left), Box::new(right())), line, end),
            "binary" if rest.len() > 1 => Expr::infix(left, right()),
            "typed" => Expr::typed(left, self.vb_declared(last, depth)),
            "member" => self.vb_member(left, last),
            "call" | "command_call" => Expr::call(left, self.vb_values(&self.children(last), depth), end),
            "array_type" => Expr::new(Node::Array(Box::new(left), self.vb_values(&self.children(last), depth)), line, end),
            _ => left,
        }
    }

    /// `left` and the `.a` at `id`.
    fn vb_member(&self, left: Expr, id: u32) -> Expr {
        match self.children(id).get(1) {
            Some(field) => Expr::member(left, name(self.text(*field)), self.line(*field)),
            None => left,
        }
    }

    fn vb_values(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let values = parts.iter().filter(|part| self.vb_is_value(**part));
        values.map(|part| self.vb_expression(*part, depth + 1)).collect()
    }

    /// The first value among `parts`.
    fn vb_value(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        let found = parts.iter().find(|part| self.vb_is_value(**part));
        found.map(|part| self.vb_expression(*part, depth + 1))
    }

    /// The value of a statement that must have one.
    fn vb_given(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.last().map_or(1, |last| self.end_line(*last));
        self.vb_value(parts, depth).unwrap_or_else(|| Expr::nothing(line, line))
    }

    /// The type of an `as_clause`.
    fn vb_declared(&self, id: u32, depth: u32) -> Expr {
        self.vb_given(&self.children(id), depth)
    }

    fn vb_find(&self, parts: &[u32], kind: &str) -> Option<Vec<u32>> {
        parts.iter().find(|part| self.kind(**part) == kind).map(|part| self.children(*part))
    }

    /// The statements of the body among `parts`.
    fn vb_block(&self, parts: &[u32], depth: u32) -> Option<Vec<Expr>> {
        self.vb_find(parts, "body").map(|body| self.vb_lines(&body, depth))
    }

    fn vb_body(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        Expr::body(self.vb_block(parts, depth).unwrap_or_default(), line, end)
    }

    fn vb_lines(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        parts.iter().filter_map(|part| self.vb_statement(*part, depth + 1)).collect()
    }

    fn vb_statement(&self, id: u32, depth: u32) -> Option<Expr> {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let given = || Box::new(self.vb_given(&parts, depth));
        let body = || Box::new(self.vb_body(&parts, line, end, depth));
        let values = || self.vb_values(&parts, depth);
        let node = match self.kind(id) {
            "attribute_list" => Node::Body(values()),
            "expression_statement" => return Some(Expr::group(values(), line, end)),
            "declaration" => {
                let split = parts.iter().position(|part| self.kind(*part) != "modifier").unwrap_or(parts.len());
                let modifiers: Vec<&[u8]> = parts[..split].iter().map(|part| self.text(*part)).collect();
                let items = match parts.get(split).filter(|part| self.kind(**part).ends_with("_definition")) {
                    Some(part) => self.vb_statement(*part, depth).into_iter().collect(),
                    None => values(),
                };
                return Some(Expr::declared(&modifiers, items, line, end));
            }
            "routine_definition" => return Some(self.vb_routine(&parts, line, end, depth)),
            "type_definition" => {
                let word = parts.first().map_or_else(Vec::new, |word| self.text(*word).to_ascii_lowercase());
                let named = parts.iter().rfind(|part| self.kind(**part) == "identifier");
                let named = named.map_or_else(String::new, |named| name(self.text(*named)));
                return Some(Expr::class(&word, named, self.vb_block(&parts, depth).unwrap_or_default(), line, end));
            }
            "if_statement" => {
                let items = self.vb_block(&parts, depth).unwrap_or_else(|| {
                    let inline = |part: &u32| match self.kind(*part) {
                        "inline_body" => self.vb_lines(&self.children(*part), depth),
                        _ => self.vb_statement(*part, depth).filter(|_| self.kind(*part) == "else_clause").into_iter().collect(),
                    };
                    parts.iter().flat_map(inline).collect()
                });
                return Some(Expr::conditional(*given(), items, line, end));
            }
            "elseif_clause" => Node::Clause(Clause::Arm, Some(given())),
            "else_clause" => Node::Clause(Clause::Else, None),
            "finally_clause" => Node::Clause(Clause::Finally, None),
            "case_clause" if parts.iter().any(|part| self.kind(*part) == "else") => Node::Clause(Clause::Else, None),
            "case_clause" => Node::Clause(Clause::Arm, Some(Box::new(Expr::new(Node::Merge(values()), line, end)))),
            "catch_clause" => {
                let test = self.vb_find(&parts, "when_clause").map(|when| self.vb_given(&when, depth));
                return Some(Expr::caught(self.vb_value(&parts, depth), test, line, end));
            }
            "for_statement" => {
                let inner = parts.iter().position(|part| self.kind(*part) == "body").unwrap_or(parts.len());
                let within = parts.iter().position(|part| self.kind(*part) == "in").unwrap_or(inner);
                let mut head = self.vb_given(&parts[..within], depth);
                if within < inner {
                    head = Expr::assign(head, self.vb_given(&parts[within..inner], depth), false);
                }
                return Some(Expr::walked(head, *body(), line, end));
            }
            "do_statement" => {
                let inner = parts.iter().position(|part| self.kind(*part) == "body").unwrap_or(parts.len());
                let until = |parts: &[u32]| {
                    let clause = parts.iter().find(|part| matches!(self.kind(**part), "while_clause" | "until_clause"));
                    clause.map(|clause| Box::new(self.vb_given(&self.children(*clause), depth)))
                };
                match (until(&parts[..inner]), until(&parts[inner..])) {
                    (None, Some(after)) => Node::Repeat(body(), after),
                    (before, _) => Node::While(before.unwrap_or_else(|| Box::new(Expr::nothing(line, line))), body()),
                }
            }
            "while_statement" => Node::While(given(), body()),
            "select_statement" => {
                return Some(Expr::choice(*given(), self.vb_block(&parts, depth).unwrap_or_default(), line, end));
            }
            "try_statement" => return Some(Expr::attempt(self.vb_block(&parts, depth).unwrap_or_default(), line, end)),
            "with_statement" => Node::With(given(), body()),
            "using_statement" => {
                return Some(Expr::headed(Expr::new(Node::Declare(values()), line, line), body().node, line, end));
            }
            "synclock_statement" => {
                return Some(Expr::headed(Expr::new(Node::Merge(vec![*given()]), line, line), body().node, line, end));
            }
            "return_statement" | "yield_statement" => Node::Return(self.vb_value(&parts, depth).map(Box::new)),
            "throw_statement" | "error_statement" | "erase_statement" | "remove_handler_statement" => Node::Merge(values()),
            "raise_event_statement" => return Some(*given()),
            "add_handler_statement" => return Some(Expr::handled(values(), line, end)),
            "redim_statement" => {
                let preserve = parts.iter().any(|part| self.kind(*part) == "preserve");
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

    fn vb_routine(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let word = parts.first().map_or_else(Vec::new, |word| self.text(*word).to_ascii_lowercase());
        let named = parts.get(1).filter(|part| self.kind(**part) == "identifier");
        let found = |kind: &str| self.vb_find(parts, kind);
        let value = found("initial_value").and_then(|value| self.vb_value(&value, depth));
        let routine = Routine {
            name: Some(named.map_or_else(|| name(&word), |named| name(self.text(*named)))),
            params: self.vb_values(&found("parameters").unwrap_or_default(), depth),
            result: found("as_clause").map(|of| self.vb_given(&of, depth)),
            body: self.vb_block(parts, depth).map(|items| Expr::body(items, line, end)),
            ..Routine::default()
        };
        Expr::routine(&word, routine, value, line, end)
    }

    fn vb_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let node = match self.kind(id) {
            "identifier" => Node::Name(name(self.text(id))),
            "string" => holes(self.text(id), line, depth),
            "unary" => return Expr::prefixed(self.vb_given(&parts, depth), line),
            "with_member" => {
                let subject = Expr::new(Node::Subject, line, line);
                return parts.first().map_or_else(|| Expr::nothing(line, end), |access| self.vb_member(subject, *access));
            }
            "parenthesized_expression" => return Expr::group(self.vb_values(&parts, depth), line, end),
            "array" | "members" => Node::List(self.vb_values(&parts, depth)),
            "new_expression" => return self.vb_creation(&parts, line, end, depth),
            "lambda" => {
                let result = match self.vb_find(&parts, "lambda_branch") {
                    Some(inner) => {
                        let mut values = self.vb_values(&inner, depth).into_iter();
                        let mut next = || values.next().unwrap_or_else(|| Expr::nothing(line, line));
                        let mut arms = vec![(Some(next()), next())];
                        if inner.iter().any(|part| self.kind(*part) == "else") {
                            arms.push((None, next()));
                        }
                        Some(Expr::new(Node::Branch(arms), line, end))
                    }
                    None => self.vb_block(&parts, depth).map(|items| Expr::body(items, line, end)),
                };
                Node::Routine(Box::new(Routine {
                    params: self.vb_values(&self.vb_find(&parts, "parameters").unwrap_or_default(), depth),
                    body: result.or_else(|| self.vb_value(&parts, depth)),
                    ..Routine::default()
                }))
            }
            "query" => {
                let mut items = Vec::new();
                for part in parts.iter().copied() {
                    if self.kind(part) == "query_source" {
                        let list = self.vb_given(&self.children(part), depth);
                        let target = items.pop();
                        items.push(Expr::drawn(target, list));
                    } else if self.vb_is_value(part) {
                        items.push(self.vb_expression(part, depth + 1));
                    }
                }
                Node::Query(items)
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn vb_creation(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let mut class: Option<Expr> = None;
        for part in self.vb_find(parts, "type_name").unwrap_or_default() {
            class = match (self.kind(part), class) {
                ("identifier", _) => Some(Expr::new(Node::Name(name(self.text(part))), line, self.line(part))),
                ("member_access", Some(class)) => Some(self.vb_member(class, part)),
                (_, class) => class,
            };
        }
        let array = parts.iter().any(|part| self.kind(*part) == "bounds");
        let given = parts.iter().filter(|part| matches!(self.kind(**part), "call_arguments" | "bounds"));
        let args = given.flat_map(|part| self.vb_values(&self.children(*part), depth)).collect();
        let filled = self.vb_find(parts, "initializer");
        let held = filled.as_deref().unwrap_or(parts);
        let values = self.vb_find(held, "members").or_else(|| self.vb_find(held, "array")).unwrap_or_default();
        Expr::made_by(class, args, array, self.vb_values(&values, depth), line, end)
    }
}
