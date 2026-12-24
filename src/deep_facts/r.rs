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

    fn contain(&mut self, name: String, bases: Vec<String>, line: u32) {
        let owner = self.owner();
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
            for child in self.children(self.stack[0].node) {
                if !matches!(self.kind(child), "newline" | ";") {
                    let statement = self.r_expression(child, 0);
                    Writer(self).statement(&statement);
                }
            }
        }
        let line = self.line_starts.len() as u32;
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn r_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(self.kind(at), "binary" | "assignment" | "right_assignment" | "pipe" | "member" | "call" | "index") {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push(children);
            at = first;
        }
        let mut left = self.r_operand(at, depth);
        for children in chain.into_iter().rev() {
            left = self.r_step(left, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn r_step(&self, left: Expr, rest: &[u32], depth: u32) -> Expr {
        let line = left.line();
        let node = match *rest {
            [list] if self.kind(list) == "call_arguments" => Node::Call(Box::new(left), self.r_arguments(list, depth)),
            [list] => Node::Index(Box::new(left), self.r_arguments(list, depth)),
            [op, field, ..] if matches!(self.kind(op), "$" | "@" | "::" | ":::") => {
                if self.kind(field) == "paren_expression" {
                    let field = Arg { name: None, value: Some(self.r_nested(field, depth)) };
                    Node::Index(Box::new(left), vec![field])
                } else {
                    Node::Member(Box::new(left), unquote(self.text(field)), self.line(field))
                }
            }
            [op, right, ..] => return Expr::binary(self.text(op), left, self.r_nested(right, depth)),
            [] => return left,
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
        let children = self.children(id);
        let last = |back: usize| match children.len().checked_sub(back) {
            Some(index) => self.r_nested(children[index], depth),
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
                let items = children.iter().filter(|child| !matches!(self.kind(**child), "newline" | ";" | "{" | "}"));
                Node::Block(items.map(|child| self.r_nested(*child, depth)).collect())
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
                let header = self.child_of_kind(id, "for_header").map_or_else(Vec::new, |header| self.children(header));
                let name = header.get(1).map_or_else(String::new, |name| unquote(self.text(*name)));
                let over = header.get(3).map_or_else(|| Expr::new(Node::Constant, line), |over| self.r_nested(*over, depth));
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
        for child in self.children(list) {
            let arg = match self.kind(child) {
                "(" | ")" | "[" | "]" | "[[" | "]]" => continue,
                "," => {
                    args.push(Arg { name: None, value: None });
                    continue;
                }
                "named_argument" | "parameter" => {
                    let parts = self.children(child);
                    let value = parts.get(2).map(|value| self.r_nested(*value, depth));
                    Arg { name: parts.first().map(|name| unquote(self.text(*name))), value }
                }
                _ => Arg { name: None, value: Some(self.r_nested(child, depth)) },
            };
            if let Some(last) = args.last_mut() {
                *last = arg;
            }
        }
        if matches!(args[..], [Arg { name: None, value: None }]) {
            args.clear();
        }
        args
    }
}
