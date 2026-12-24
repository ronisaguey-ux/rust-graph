//! Julia off the CST: the tree `src/parser/julia.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/julia_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::julia_record::Writer;
use crate::parser::julia_tree::{named, unquoted, Expr, Node, Path, Try};

impl Walker<'_> {
    pub(crate) fn run_julia(&mut self) {
        if !self.nodes.is_empty() {
            for child in self.children(self.stack[0].node) {
                if !self.julia_separates(child) {
                    let statement = self.julia_expression(child, 0);
                    Writer(self).statement(&statement);
                }
            }
        }
        let line = self.line_starts.len() as u32;
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn julia_separates(&self, id: u32) -> bool {
        matches!(self.kind(id), "newline" | ";" | "," | "bare_comma" | "space" | "argument_space")
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn julia_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "tuple" | "splat_expression" | "binary" | "ternary" | "pipe_expression" | "where_expression"
                | "arrow_function" | "type_assertion" | "member" | "call" | "index" | "parameterized_type" | "do_call"
                | "transpose"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.julia_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.julia_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn julia_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let node = match self.kind(id) {
            "assignment" | "binary" | "pipe_expression" if rest.len() > 1 => {
                return Expr::infix(self.text(rest[0]), left, self.julia_nested(last, depth));
            }
            "tuple" if rest.len() > 1 => return Expr::comma(left, self.julia_nested(last, depth)),
            "tuple" => Node::Tuple(vec![left]),
            "ternary" => {
                let arms = self.children(last);
                let mut sides = vec![left];
                sides.extend(arms.get(1).map(|then| self.julia_nested(*then, depth)));
                sides.extend(arms.get(3).map(|_| self.julia_value(&arms[3..], depth)));
                Node::Merge(sides)
            }
            "where_expression" => Node::Where(Box::new(left)),
            "arrow_function" => Node::Lambda(Box::new(left), Box::new(self.julia_value(&rest[1..], depth))),
            "type_assertion" => Node::Typed(Some(Box::new(left)), Box::new(self.julia_nested(last, depth))),
            "member" if self.kind(last) == "call_arguments" => return Expr::call(left, self.julia_items(last, depth), end),
            "member" => return Expr::member(left, self.julia_field(last, depth)),
            "call" => return Expr::call(left, self.julia_items(last, depth), end),
            "index" => Node::Index(Box::new(left), self.julia_items(last, depth)),
            "parameterized_type" => Node::Curly(Box::new(left), self.julia_items(last, depth)),
            "do_call" => {
                let parts = self.children(last);
                // What the block is handed stands on the line of the `do`.
                let given = parts.get(1).filter(|first| self.julia_starts(**first)).map_or(1, |_| 2);
                Node::Do(Box::new(left), Box::new(self.julia_block(&parts[given.min(parts.len())..], line, depth)))
            }
            _ => return left,
        };
        Expr::new(node, line, end)
    }

    /// True for an expression that follows a header word on its own line, and
    /// not for a statement of the block under it.
    fn julia_starts(&self, id: u32) -> bool {
        !self.julia_separates(id) && !matches!(self.kind(id), "expression_statement" | "end") && !self.julia_defines(id)
    }

    fn julia_defines(&self, id: u32) -> bool {
        matches!(
            self.kind(id),
            "module_definition" | "function_definition" | "macro_definition" | "struct_definition" | "abstract_type"
                | "primitive_type" | "type_group" | "using_statement" | "import_statement" | "export_statement"
                | "const_declaration"
        )
    }

    fn julia_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::new(Node::Constant, self.line(id), self.end_line(id));
        }
        self.julia_expression(id, depth + 1)
    }

    /// `x` or `x = y`, flat among the children of what holds it.
    fn julia_value(&self, parts: &[u32], depth: u32) -> Expr {
        let left = self.julia_nested(parts[0], depth);
        match parts {
            [_, op, right, ..] if self.kind(*op) == "assignment_operator" => {
                Expr::infix(self.text(*op), left, self.julia_nested(*right, depth))
            }
            _ => left,
        }
    }

    /// The statements among `parts`.
    fn julia_block(&self, parts: &[u32], line: u32, depth: u32) -> Expr {
        let items: Vec<Expr> = parts
            .iter()
            .filter(|part| !self.julia_separates(**part) && self.kind(**part) != "end")
            .map(|part| self.julia_nested(*part, depth))
            .collect();
        let end = parts.last().map_or(line, |last| self.end_line(*last));
        Expr::new(Node::Block(items), line, end)
    }

    fn julia_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        // `word head body end`, where the head may take two words.
        let head = |at: usize| match parts.get(at) {
            Some(head) => Box::new(self.julia_nested(*head, depth)),
            None => Box::new(Expr::new(Node::Constant, line, end)),
        };
        let body = |from: usize| Box::new(self.julia_block(&parts[from.min(parts.len())..], line, depth));
        let node = match self.kind(id) {
            "identifier" => named(self.text(id)),
            "string" => unquoted(self.text(id)),
            "expression_statement" => return *head(0),
            "unary" | "product" => Node::Merge(vec![*head(1)]),
            "type_only" => Node::Typed(None, head(1)),
            "quoted" => return *head(1),
            "interpolation" => Node::Interpolated(head(1)),
            "group" => Node::Tuple(self.julia_items(id, depth)),
            "array" | "braces" => Node::Merge(self.julia_items(id, depth)),
            "interpolated_string" => Node::Merge(self.julia_string(&parts, depth)),
            "macro_call" => {
                let args = parts.iter().skip(1).filter(|part| !self.julia_separates(**part));
                Node::Macro(self.text_string(parts[0]), args.map(|arg| self.julia_nested(*arg, depth)).collect())
            }
            "module_definition" => Node::Module(head(1), body(2)),
            "function_definition" => Node::Function(head(1), body(2)),
            "macro_definition" => Node::MacroDefinition(head(1), body(2)),
            "struct_definition" | "abstract_type" | "primitive_type" => {
                let at = 1 + usize::from(self.kind(parts[0]) != "struct");
                Node::Type(head(at), body(at + 1))
            }
            "begin_block" | "quote_block" | "type_group" => return *body(1),
            "let_expression" => {
                let bindings = parts.iter().filter(|part| self.kind(**part) == "binding");
                let mut items: Vec<Expr> = bindings.map(|part| self.julia_value(&self.children(*part), depth)).collect();
                let from = parts.iter().rposition(|part| self.kind(*part) == "binding").map_or(1, |last| last + 1);
                items.push(*body(from));
                Node::Block(items)
            }
            "if_expression" => self.julia_branch(&parts, depth),
            "for_expression" => {
                let from = parts.iter().rposition(|part| self.kind(*part) == "iteration").map_or(1, |last| last + 1);
                Node::For(self.julia_iterations(&parts, depth), body(from))
            }
            "while_expression" => Node::While(head(1), body(2)),
            "try_expression" => self.julia_attempt(&parts, line, depth),
            "return_expression" => Node::Return((parts.len() > 1).then(|| head(1))),
            "const_declaration" | "declaration" => Node::Declare(head(1)),
            "using_statement" | "import_statement" => Node::Import(self.julia_paths(&parts, depth)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// The items of a bracket. The clauses of a comprehension belong to the
    /// item before them.
    fn julia_items(&self, id: u32, depth: u32) -> Vec<Expr> {
        let parts = self.children(id);
        let mut items: Vec<Expr> = Vec::new();
        for part in &parts[1.min(parts.len())..] {
            match self.kind(*part) {
                _ if self.julia_separates(*part) => {}
                ")" | "]" | "}" | "call_close" | "index_close" | "curly_close" | "field_close" => {}
                clause @ ("for_clause" | "if_clause") => {
                    let mut sides: Vec<Expr> = items.pop().into_iter().collect();
                    let line = sides.first().map_or_else(|| self.line(*part), |side| side.line);
                    let inner = self.children(*part);
                    if clause == "if_clause" {
                        sides.extend(inner.get(1).map(|test| self.julia_nested(*test, depth)));
                    } else {
                        for (target, over) in self.julia_iterations(&inner, depth) {
                            sides.push(target);
                            sides.push(over);
                        }
                    }
                    items.push(Expr::new(Node::Merge(sides), line, self.end_line(*part)));
                }
                _ => items.push(self.julia_nested(*part, depth)),
            }
        }
        items
    }

    fn julia_iterations(&self, parts: &[u32], depth: u32) -> Vec<(Expr, Expr)> {
        let found = parts.iter().filter(|part| self.kind(**part) == "iteration").map(|part| self.children(*part));
        let sides = |part: Vec<u32>| {
            let over = part.get(2).map(|over| self.julia_nested(*over, depth));
            Expr::iteration(self.julia_nested(part[0], depth), over)
        };
        found.filter(|part| !part.is_empty()).map(sides).collect()
    }

    fn julia_string(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let mut found = Vec::new();
        for part in parts {
            match self.kind(*part) {
                "string_field" => found.append(&mut self.julia_items(*part, depth)),
                "string_name" => found.push(Expr::new(named(&self.text(*part)[1..]), self.line(*part), self.end_line(*part))),
                _ => {}
            }
        }
        found
    }

    fn julia_field(&self, id: u32, depth: u32) -> Expr {
        match self.kind(id) {
            "identifier" | "symbol" => Expr::new(named(self.text(id)), self.line(id), self.end_line(id)),
            "string" => Expr::new(Node::Constant, self.line(id), self.end_line(id)),
            _ => self.julia_nested(id, depth),
        }
    }

    fn julia_branch(&self, parts: &[u32], depth: u32) -> Node {
        let is_arm = |part: &u32| matches!(self.kind(*part), "elseif_clause" | "else_clause");
        let arms = parts.iter().position(is_arm).unwrap_or(parts.len());
        let mut other = None;
        for arm in parts[arms..].iter().rev().filter(|part| is_arm(part)) {
            let (line, inner) = (self.line(*arm), self.children(*arm));
            other = Some(if self.kind(*arm) == "else_clause" {
                self.julia_block(&inner[1..], line, depth)
            } else {
                Expr::new(self.julia_arm(&inner, line, other, depth), line, self.end_line(*arm))
            });
        }
        self.julia_arm(&parts[..arms], self.line(parts[0]), other, depth)
    }

    fn julia_arm(&self, parts: &[u32], line: u32, other: Option<Expr>, depth: u32) -> Node {
        let test = parts.get(1).map_or_else(|| Expr::new(Node::Constant, line, line), |test| self.julia_nested(*test, depth));
        let then = self.julia_block(&parts[2.min(parts.len())..], line, depth);
        Node::If(Box::new(test), Box::new(then), other.map(Box::new))
    }

    fn julia_attempt(&self, parts: &[u32], line: u32, depth: u32) -> Node {
        let is_clause = |part: &u32| matches!(self.kind(*part), "catch_clause" | "else_clause" | "finally_clause");
        let body = parts.iter().position(is_clause).unwrap_or(parts.len());
        let mut found = Try { body: self.julia_block(&parts[1..body.max(1)], line, depth), catch: None, other: None, last: None };
        for clause in parts.iter().filter(|part| is_clause(part)) {
            let (at, inner) = (self.line(*clause), self.children(*clause));
            match self.kind(*clause) {
                "catch_clause" => {
                    let name = inner.get(1).filter(|name| self.kind(**name) == "identifier").map(|name| self.text_string(*name));
                    let from = 1 + usize::from(name.is_some());
                    found.catch = Some((name, self.julia_block(&inner[from..], at, depth)));
                }
                "else_clause" => found.other = Some(self.julia_block(&inner[1..], at, depth)),
                _ => found.last = Some(self.julia_block(&inner[1..], at, depth)),
            }
        }
        Node::Try(Box::new(found))
    }

    fn julia_paths(&self, parts: &[u32], depth: u32) -> Vec<Path> {
        let mut paths = Vec::new();
        for (at, part) in parts.iter().enumerate().filter(|(_, part)| self.kind(**part) == "import_path") {
            let inner = self.children(*part);
            let renamed = inner.iter().position(|part| self.kind(*part) == "as");
            let named = &inner[..renamed.unwrap_or(inner.len())];
            let dots = named.first().filter(|first| self.kind(**first) == "import_dots").map_or(&b""[..], |dots| self.text(*dots));
            let names = named.iter().filter(|part| !matches!(self.kind(**part), "." | "import_dots"));
            let names: Vec<Expr> = names.map(|name| self.julia_field(*name, depth)).collect();
            let alias = renamed.and_then(|at| inner.get(at + 1)).map(|alias| self.text_string(*alias));
            let mut path = Path::new(dots, &names, alias);
            path.from = parts.get(at + 1).is_some_and(|next| self.kind(*next) == ":");
            paths.push(path);
        }
        paths
    }
}
