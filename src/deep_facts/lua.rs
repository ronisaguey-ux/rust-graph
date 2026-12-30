//! Lua off the CST: the tree `src/parser/lua.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/lua_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::lua_record::Writer;
use crate::parser::lua_tree::{call, field, index, routine, stored, table, text};

impl Walker<'_> {
    pub(crate) fn run_lua(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.lua_items_of(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn lua_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(self.kind(at), "binary" | "member" | "call" | "element_reference") {
            let first = self.node(at).first_child;
            if first == NONE {
                break;
            }
            chain.push(at);
            at = first;
        }
        let mut left = self.lua_operand(at, depth);
        for at in chain.into_iter().rev() {
            left = self.lua_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn lua_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let mut child = if first != NONE { self.node(first).next_sibling } else { NONE };
        if child == NONE {
            return left;
        }
        let mut rest_len = 0usize;
        let mut last = child;
        while child != NONE {
            rest_len += 1;
            last = child;
            child = self.node(child).next_sibling;
        }
        let end = self.end_line(id);
        match self.kind(id) {
            "binary" if rest_len > 1 => Expr::infix(left, self.lua_nested(last, depth)),
            "member" if rest_len > 1 => Expr::member(left, self.text(last), self.line(last)),
            "call" => match self.kind(last) {
                "string_argument" => call(left, vec![Expr::new(text(self.text(last)), self.line(last), self.end_line(last))], end),
                "table_argument" => {
                    call(left, vec![Expr::new(table(self.lua_items_of(last, depth)), self.line(last), self.end_line(last))], end)
                }
                _ => call(left, self.lua_items_of(last, depth), end),
            },
            "element_reference" => index(left, self.lua_items_of(last, depth), end),
            _ => left,
        }
    }

    fn lua_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.lua_expression(id, depth + 1)
    }

    /// The values and the statements among sibling chain starting at `child`,
    /// without what separates or encloses them.
    fn lua_items_from(&self, mut child: u32, depth: u32) -> Vec<Expr> {
        let mut out = Vec::new();
        while child != NONE {
            if self.lua_is_value(child) {
                out.push(self.lua_nested(child, depth));
            }
            child = self.node(child).next_sibling;
        }
        out
    }

    fn lua_items_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.lua_items_from(self.node(id).first_child, depth)
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn lua_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "identifier" | "constant" | "string" | "bad_string" | "declared_name" | "table" | "function_expression" => true,
            "block" | "parameters" | "elseif_clause" | "else_clause" => false,
            _ => self.node(id).first_child != NONE,
        }
    }

    fn lua_block_of(&self, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let line = if first != NONE { self.line(first) } else { 1 };
        self.child_of_kind(id, "block").map_or_else(
            || Expr::nothing(line, line),
            |block| Expr::body(self.lua_items_of(block, depth), line, self.end_line(block)),
        )
    }

    /// The first value among children of `id`, or nothing.
    fn lua_valued_of(&self, id: u32, depth: u32) -> Expr {
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.lua_is_value(child) {
                return self.lua_nested(child, depth);
            }
            child = self.node(child).next_sibling;
        }
        Expr::nothing(1, 1)
    }

    /// `targets = values`
    fn lua_stored_of(&self, id: u32, depth: u32) -> Expr {
        let mut targets = Vec::new();
        let mut values = Vec::new();
        let mut after_eq = false;
        let mut child = self.node(id).first_child;
        while child != NONE {
            if !after_eq && self.kind(child) == "=" {
                after_eq = true;
            } else if self.lua_is_value(child) {
                let expr = self.lua_nested(child, depth);
                if after_eq {
                    values.push(expr);
                } else {
                    targets.push(expr);
                }
            }
            child = self.node(child).next_sibling;
        }
        stored(targets, values, self.line(id), self.end_line(id))
    }

    fn lua_routine_of(&self, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let word = if first != NONE { self.text(first) } else { b"" };
        let name = self.child_of_kind(id, "routine_name").map(|name| self.text(name));
        let params = self.child_of_kind(id, "parameters").map_or_else(Vec::new, |params| self.lua_items_of(params, depth));
        routine(word, name, params, self.lua_block_of(id, depth), self.line(id), self.end_line(id))
    }

    fn lua_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let node = match self.kind(id) {
            "identifier" => Node::Name(String::from_utf8_lossy(self.text(id)).into_owned()),
            "declared_name" => return Expr::declared(self.text(id), line),
            "string" => text(self.text(id)),
            "unary" => {
                let inner = self.lua_items_of(id, depth).pop().unwrap_or_else(|| Expr::nothing(line, line));
                return inner.marked(b"-", line, end);
            }
            "parenthesized_expression" => return Expr::list(self.lua_items_of(id, depth), false, line, end),
            "table" => table(self.lua_items_of(id, depth)),
            "named_field" => {
                let first = self.node(id).first_child;
                let key_bytes = if first != NONE { self.text(first) } else { b"" };
                let key = Expr::declared(key_bytes, line);
                let next = if first != NONE { self.node(first).next_sibling } else { NONE };
                return field(vec![key], self.lua_items_from(next, depth).pop(), line, end);
            }
            "keyed_field" => {
                let first = self.node(id).first_child;
                let key = if first != NONE { self.lua_items_of(first, depth) } else { Vec::new() };
                let next = if first != NONE { self.node(first).next_sibling } else { NONE };
                return field(key, self.lua_items_from(next, depth).pop(), line, end);
            }
            "local_function" | "function_declaration" | "function_expression" => return self.lua_routine_of(id, depth),
            "local_declaration" | "expression_statement" => return self.lua_stored_of(id, depth),
            "if_statement" => {
                let mut arms = vec![(Some(self.lua_valued_of(id, depth)), self.lua_block_of(id, depth))];
                let mut child = self.node(id).first_child;
                while child != NONE {
                    match self.kind(child) {
                        "elseif_clause" => arms.push((Some(self.lua_valued_of(child, depth)), self.lua_block_of(child, depth))),
                        "else_clause" => arms.push((None, self.lua_block_of(child, depth))),
                        _ => {}
                    }
                    child = self.node(child).next_sibling;
                }
                Node::Branch(arms)
            }
            "while_statement" => Node::While(Box::new(self.lua_valued_of(id, depth)), Box::new(self.lua_block_of(id, depth))),
            "for_statement" => {
                let head = self.lua_items_of(id, depth);
                let mut names = 0usize;
                let mut child = self.node(id).first_child;
                while child != NONE {
                    if self.kind(child) == "declared_name" {
                        names += 1;
                    }
                    child = self.node(child).next_sibling;
                }
                Expr::walked(head, names, self.lua_block_of(id, depth), line)
            }
            "repeat_statement" => {
                let test = self.child_of_kind(id, "until").map(|_| self.lua_valued_of(id, depth));
                Expr::repeated(self.lua_block_of(id, depth), test, line)
            }
            "do_statement" => return self.lua_block_of(id, depth),
            "return_statement" => {
                let values = self.lua_items_of(id, depth);
                let first = self.node(id).first_child;
                let second = if first != NONE { self.node(first).next_sibling } else { NONE };
                let at = if second != NONE { self.line(second) } else { line };
                Node::Return((!values.is_empty()).then(|| Box::new(Expr::list(values, false, at, end))))
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }
}
