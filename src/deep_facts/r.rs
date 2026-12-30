//! R off the CST: the tree `src/parser/r.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/r_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::r_record::{unquote, Arg, Expr, Function, Node, Sink, Writer};

impl Sink for Walker<'_> {
    fn facts(&mut self) -> &mut Facts {
        &mut self.facts
    }

    fn event(&mut self, text: &str) {
        Walker::event(self, text);
    }

    fn call(&mut self, path: String, line: u32) -> usize {
        self.push_call(path, line)
    }

    fn open_in(&mut self, name: String, owner: String, params: Vec<String>, line: u32) {
        let symbol = self.add_symbol(name, owner, KIND_FUNCTION, line, params);
        let (class, receiver) = (String::new(), String::new());
        self.stack.push(Frame { node: 0, symbol, class, receiver, container: false, defines: Some(symbol) });
    }

    fn contain_in(&mut self, name: String, owner: String, bases: Vec<String>, line: u32) {
        let around = self.stack.last().map_or(0, |frame| frame.symbol);
        let symbol = self.add_symbol(name.clone(), owner, KIND_CLASS, line, Vec::new());
        self.facts.symbols[symbol].bases = bases;
        self.stack.push(Frame {
            node: 0,
            symbol: around,
            class: name,
            receiver: String::new(),
            container: true,
            defines: Some(symbol),
        });
    }

    fn owner(&self) -> String {
        self.stack.last().map_or_else(String::new, |frame| frame.class.clone())
    }

    fn close(&mut self, end: u32) {
        if let Some(symbol) = self.stack.pop().and_then(|frame| frame.defines) {
            self.facts.symbols[symbol].end_line = end;
        }
    }
}

impl Walker<'_> {
    pub(crate) fn run_r(&mut self) {
        if !self.nodes.is_empty() {
            let mut child = self.node(self.stack[0].node).first_child;
            while child != NONE {
                if !matches!(self.kind(child), "newline" | ";") {
                    let statement = self.r_expression(child, 0);
                    Writer(self).statement(&statement);
                }
                child = self.node(child).next_sibling;
            }
        }
        let line = self.line_starts.len() as u32;
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The `back`-th child from the end (`back == 1` is the last child, `back == 2`
    /// is second-to-last), without allocating a `Vec`.
    #[inline]
    fn r_child_from_end(&self, id: u32, back: usize) -> Option<u32> {
        let mut prev = NONE;
        let mut last = NONE;
        let mut child = self.node(id).first_child;
        while child != NONE {
            prev = last;
            last = child;
            child = self.node(child).next_sibling;
        }
        match back {
            1 if last != NONE => Some(last),
            2 if prev != NONE => Some(prev),
            _ => None,
        }
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn r_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(self.kind(at), "binary" | "assignment" | "right_assignment" | "pipe" | "member" | "call" | "index") {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            chain.push(first);
            at = first;
        }
        let mut left = self.r_operand(at, depth);
        for first in chain.into_iter().rev() {
            left = self.r_step(left, self.node(first).next_sibling, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn r_step(&self, left: Expr, second: u32, depth: u32) -> Expr {
        if second == NONE {
            return left;
        }
        let line = left.line();
        let third = self.node(second).next_sibling;
        let node = if third == NONE {
            if self.kind(second) == "call_arguments" {
                Node::Call(Box::new(left), self.r_arguments(second, depth))
            } else {
                Node::Index(Box::new(left), self.r_arguments(second, depth))
            }
        } else if matches!(self.kind(second), "$" | "@" | "::" | ":::") {
            if self.kind(third) == "paren_expression" {
                let field = Arg { name: None, value: Some(self.r_nested(third, depth)) };
                Node::Index(Box::new(left), vec![field])
            } else {
                Node::Member(Box::new(left), unquote(self.text(third)), self.line(third))
            }
        } else {
            return Expr::binary(self.text(second), left, self.r_nested(third, depth));
        };
        Expr::new(node, line)
    }

    fn r_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::new(Node::Constant, self.line(id));
        }
        self.r_expression(id, depth + 1)
    }

    fn r_operand(&self, id: u32, depth: u32) -> Expr {
        let line = self.line(id);
        let last = |back: usize| match self.r_child_from_end(id, back) {
            Some(child) => self.r_nested(child, depth),
            None => Expr::new(Node::Constant, line),
        };
        let test = || self.child_of_kind(id, "paren_expression").map(|test| Box::new(self.r_nested(test, depth)));
        let node = match self.kind(id) {
            "identifier" => Node::Name(unquote(self.text(id))),
            "string" => Node::Text(unquote(self.text(id))),
            "expression_statement" | "else_clause" => return last(1),
            "paren_expression" => return last(2),
            "unary" => Node::Merge(vec![last(1)]),
            "block" => {
                let mut items = Vec::new();
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if !matches!(self.kind(child), "newline" | ";" | "{" | "}") {
                        items.push(self.r_nested(child, depth));
                    }
                    child = self.node(child).next_sibling;
                }
                Node::Block(items)
            }
            "function_literal" => {
                let params = self.child_of_kind(id, "parameters").map_or_else(Vec::new, |list| self.r_arguments(list, depth));
                Node::Function(Box::new(Function { params, body: last(1), end: self.end_line(id) }))
            }
            "if_expression" => {
                let other = self.child_of_kind(id, "else_clause");
                let test = test().unwrap_or_else(|| Box::new(Expr::new(Node::Constant, line)));
                let then = Box::new(last(1 + usize::from(other.is_some())));
                Node::If(test, then, other.map(|other| Box::new(self.r_nested(other, depth))))
            }
            "for_expression" => {
                let mut name = String::new();
                let mut over = None;
                if let Some(header) = self.child_of_kind(id, "for_header") {
                    let c0 = self.node(header).first_child;
                    let c1 = if c0 != NONE { self.node(c0).next_sibling } else { NONE };
                    let c2 = if c1 != NONE { self.node(c1).next_sibling } else { NONE };
                    let c3 = if c2 != NONE { self.node(c2).next_sibling } else { NONE };
                    if c1 != NONE {
                        name = unquote(self.text(c1));
                    }
                    if c3 != NONE {
                        over = Some(self.r_nested(c3, depth));
                    }
                }
                let over = over.unwrap_or_else(|| Expr::new(Node::Constant, line));
                Node::For(name, Box::new(over), Box::new(last(1)))
            }
            "while_expression" => Node::While(test(), Box::new(last(1))),
            "repeat_expression" => Node::While(None, Box::new(last(1))),
            _ => Node::Constant,
        };
        Expr::new(node, line)
    }

    /// The items of a list between its commas. `x[, 1]` has two and `f()` none.
    fn r_arguments(&self, list: u32, depth: u32) -> Vec<Arg> {
        let mut args = vec![Arg { name: None, value: None }];
        let mut child = self.node(list).first_child;
        while child != NONE {
            let arg = match self.kind(child) {
                "(" | ")" | "[" | "]" | "[[" | "]]" => {
                    child = self.node(child).next_sibling;
                    continue;
                }
                "," => {
                    args.push(Arg { name: None, value: None });
                    child = self.node(child).next_sibling;
                    continue;
                }
                "named_argument" | "parameter" => {
                    let p0 = self.node(child).first_child;
                    let p1 = if p0 != NONE { self.node(p0).next_sibling } else { NONE };
                    let p2 = if p1 != NONE { self.node(p1).next_sibling } else { NONE };
                    let name = (p0 != NONE).then(|| unquote(self.text(p0)));
                    let value = (p2 != NONE).then(|| self.r_nested(p2, depth));
                    Arg { name, value }
                }
                _ => Arg { name: None, value: Some(self.r_nested(child, depth)) },
            };
            if let Some(last) = args.last_mut() {
                *last = arg;
            }
            child = self.node(child).next_sibling;
        }
        if matches!(args[..], [Arg { name: None, value: None }]) {
            args.clear();
        }
        args
    }
}
