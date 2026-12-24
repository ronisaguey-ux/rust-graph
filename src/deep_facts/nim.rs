//! Nim off the CST: the tree `src/parser/nim.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/nim_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::nim_record::Writer;
use crate::parser::nim_tree::{imported, imported_from, name, unquoted, Bound, Expr, Node, Routine, Try};

impl Walker<'_> {
    pub(crate) fn run_nim(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.nim_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn nim_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "pair" | "call_with_block" | "binary" | "exported" | "annotated" | "member" | "call"
                | "element_reference" | "prefixed_string" | "command_call"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.nim_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.nim_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn nim_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        match self.kind(id) {
            "assignment" if rest.len() > 1 => Expr::assign(self.text(rest[0]), left, self.nim_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.nim_nested(last, depth)),
            "binary" if rest.len() > 1 => Expr::infix(self.text(rest[0]), left, self.nim_nested(last, depth)),
            "member" if rest.len() > 1 => Expr::member(left, name(self.text(last)), self.line(last)),
            "call" | "command_call" => Expr::call(left, self.nim_items(&self.children(last), depth), end),
            "element_reference" => {
                Expr::new(Node::Index(Box::new(left), self.nim_items(&self.children(last), depth)), line, end)
            }
            "prefixed_string" => {
                let text = Expr::new(unquoted(self.text(last)), self.line(last), end);
                Expr::call(left, vec![text], end)
            }
            "call_with_block" => {
                let inner = self.children(last);
                let given = inner.iter().find(|part| self.kind(**part) == "parameters");
                let params = given.map_or_else(Vec::new, |given| self.nim_items(&self.children(*given), depth));
                let mut parts = vec![self.nim_body(&inner, line, depth)];
                for arm in inner.iter().filter(|part| self.kind(**part).ends_with("_clause")) {
                    parts.push(self.nim_body(&self.children(*arm), self.line(*arm), depth));
                }
                let body = if parts.len() > 1 { Expr::body(parts, line, end) } else { parts.remove(0) };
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

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn nim_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.nim_is_value(**part)).map(|part| self.nim_nested(*part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn nim_is_value(&self, id: u32) -> bool {
        matches!(self.kind(id), "identifier" | "constant" | "string") || !self.children(id).is_empty()
    }

    fn nim_find(&self, parts: &[u32], kind: &str) -> Option<Vec<u32>> {
        parts.iter().find(|part| self.kind(**part) == kind).map(|part| self.children(*part))
    }

    /// The statements of the body among `parts`, if they hold one.
    fn nim_body(&self, parts: &[u32], line: u32, depth: u32) -> Expr {
        let body = self.nim_find(parts, "suite").or_else(|| self.nim_find(parts, "inline_body"));
        let end = parts.last().map_or(line, |last| self.end_line(*last));
        Expr::body(body.map_or_else(Vec::new, |body| self.nim_items(&body, depth)), line, end)
    }

    /// `a, b: int = c`, flat among the children of what holds it.
    fn nim_list(&self, parts: &[u32], depth: u32) -> Expr {
        let line = parts.first().map_or(1, |first| self.line(*first));
        let end = parts.last().map_or(line, |last| self.end_line(*last));
        Expr::list(self.nim_items(parts, depth), line, end)
    }

    fn nim_section(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        match self.nim_find(parts, "suite") {
            Some(lines) => self.nim_items(&lines, depth),
            None if parts.len() > 1 => vec![self.nim_list(&parts[1..], depth)],
            None => Vec::new(),
        }
    }

    /// The parts before the `:` that opens a body, without the first word.
    fn nim_head<'p>(&self, parts: &'p [u32]) -> &'p [u32] {
        let end = parts.iter().position(|part| {
            matches!(self.kind(*part), "then_colon" | "suite" | "inline_body" | "of_clause" | "elif_clause" | "else_clause")
        });
        parts.get(1..end.unwrap_or(parts.len())).unwrap_or_default()
    }

    fn nim_arm(&self, parts: &[u32], line: u32, depth: u32) -> (Option<Expr>, Expr) {
        let test = self.nim_list(self.nim_head(parts), depth);
        (Some(test), self.nim_body(parts, line, depth))
    }

    /// The `of`, `elif` and `else` clauses among `parts`.
    fn nim_others(&self, parts: &[u32], arms: &mut Vec<(Option<Expr>, Expr)>, depth: u32) {
        for part in parts.iter().copied() {
            let (inner, line) = (self.children(part), self.line(part));
            match self.kind(part) {
                "of_clause" | "elif_clause" => arms.push(self.nim_arm(&inner, line, depth)),
                "else_clause" => arms.push((None, self.nim_body(&inner, line, depth))),
                _ => {}
            }
        }
    }

    fn nim_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let second = || parts.get(1).map_or_else(|| Expr::nothing(line, line), |part| self.nim_nested(*part, depth));
        let node = match self.kind(id) {
            "identifier" => Node::Name(name(self.text(id))),
            "string" => unquoted(self.text(id)),
            "unary" if parts.len() > 1 => return Expr::prefixed(self.text(parts[0]), second(), line),
            "parenthesized_expression" => {
                let statements = parts.iter().any(|part| self.kind(*part) == ";");
                return Expr::group(self.nim_items(&parts, depth), statements, line, end);
            }
            "array" => Node::List(self.nim_items(&parts, depth)),
            "table" => Node::Table(self.nim_items(&parts, depth)),
            "expression_statement" => return self.nim_list(&parts, depth),
            "import_statement" | "export_statement" => {
                let except = parts.iter().position(|part| self.kind(*part) == "except").unwrap_or(parts.len());
                let names = self.nim_items(&parts[..except], depth);
                if self.kind(id) == "export_statement" { Node::Export(names) } else { imported(&names, Bound::Open) }
            }
            "include_statement" => imported(&self.nim_items(&parts, depth), Bound::Included),
            "from_statement" => {
                let import = parts.iter().position(|part| self.kind(*part) == "import").unwrap_or(parts.len());
                imported_from(&second(), &self.nim_items(&parts[import..], depth))
            }
            "type_section" => Node::Types(self.nim_section(&parts, depth)),
            "const_section" | "let_section" | "var_section" | "using_section" => Node::Body(self.nim_section(&parts, depth)),
            "if_statement" | "when_statement" => {
                let mut arms = vec![self.nim_arm(&parts, line, depth)];
                self.nim_others(&parts, &mut arms, depth);
                Node::Branch(arms)
            }
            "case_statement" => {
                let mut arms = Vec::new();
                self.nim_others(&parts, &mut arms, depth);
                Expr::choice(self.nim_list(self.nim_head(&parts), depth), arms, line, end)
            }
            "while_statement" => {
                Node::While(Box::new(self.nim_list(self.nim_head(&parts), depth)), Box::new(self.nim_body(&parts, line, depth)))
            }
            "for_statement" => {
                let head = self.nim_head(&parts);
                let within = head.iter().position(|part| self.kind(*part) == "in").unwrap_or(head.len());
                let list = self.nim_list(&head[within..], depth);
                Expr::walked(self.nim_list(&head[..within], depth), list, self.nim_body(&parts, line, depth))
            }
            "try_statement" => self.nim_attempt(&parts, line, depth),
            "block_statement" | "defer_statement" | "static_statement" => return self.nim_body(&parts, line, depth),
            "return_statement" => Node::Return((parts.len() > 1).then(|| Box::new(second()))),
            "discard_statement" | "raise_statement" | "yield_statement" => Node::Merge(vec![second()]),
            "cast_expression" => {
                let given = self.nim_find(&parts, "call_arguments").unwrap_or_default();
                Node::Merge(self.nim_items(&given, depth))
            }
            "object_type" => {
                let base = parts.iter().position(|part| self.kind(*part) == "inherit").and_then(|at| parts.get(at + 1));
                Node::Object(base.map(|base| Box::new(self.nim_nested(*base, depth))))
            }
            "routine_definition" => self.nim_routine(&parts, line, depth),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    fn nim_attempt(&self, parts: &[u32], line: u32, depth: u32) -> Node {
        let mut found = Try { body: self.nim_body(parts, line, depth), handlers: Vec::new(), last: None };
        for part in parts.iter().copied() {
            let (inner, line) = (self.children(part), self.line(part));
            match self.kind(part) {
                "except_clause" => {
                    let name = self.nim_list(self.nim_head(&inner), depth).rescued();
                    found.handlers.push((name, self.nim_body(&inner, line, depth)));
                }
                "finally_clause" => found.last = Some(self.nim_body(&inner, line, depth)),
                _ => {}
            }
        }
        Node::Try(Box::new(found))
    }

    fn nim_routine(&self, parts: &[u32], line: u32, depth: u32) -> Node {
        let named = parts.get(1).filter(|part| self.kind(**part) == "identifier");
        let given = self.nim_find(parts, "parameters").unwrap_or_default();
        Node::Routine(Box::new(Routine {
            name: named.map(|named| name(self.text(*named))),
            exported: parts.iter().any(|part| self.kind(*part) == "export_mark"),
            params: self.nim_items(&given, depth),
            returns: parts.iter().any(|part| self.kind(*part) == "result_type"),
            body: parts.iter().any(|part| self.kind(*part) == "body_equals").then(|| self.nim_body(parts, line, depth)),
        }))
    }
}
