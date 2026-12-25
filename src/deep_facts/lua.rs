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
            let items = self.lua_items(&self.children(self.stack[0].node), 0);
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
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.lua_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.lua_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn lua_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let end = self.end_line(id);
        let Some(last) = rest.last().copied() else { return left };
        let inner = || self.lua_items(&self.children(last), depth);
        match self.kind(id) {
            "binary" if rest.len() > 1 => Expr::infix(left, self.lua_nested(last, depth)),
            "member" if rest.len() > 1 => Expr::member(left, self.text(last), self.line(last)),
            "call" => match self.kind(last) {
                "string_argument" => call(left, vec![Expr::new(text(self.text(last)), self.line(last), self.end_line(last))], end),
                "table_argument" => call(left, vec![Expr::new(table(inner()), self.line(last), self.end_line(last))], end),
                _ => call(left, inner(), end),
            },
            "element_reference" => index(left, inner(), end),
            _ => left,
        }
    }

    fn lua_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.lua_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them.
    fn lua_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.lua_is_value(**part)).map(|part| self.lua_nested(*part, depth)).collect()
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn lua_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "identifier" | "constant" | "string" | "bad_string" | "declared_name" | "table" | "function_expression" => true,
            "block" | "parameters" | "elseif_clause" | "else_clause" => false,
            _ => !self.children(id).is_empty(),
        }
    }

    fn lua_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    fn lua_block(&self, parts: &[u32], depth: u32) -> Expr {
        let block = self.lua_find(parts, "block");
        let line = parts.first().map_or(1, |first| self.line(*first));
        block.map_or_else(|| Expr::nothing(line, line), |block| Expr::body(self.lua_items(&self.children(block), depth), line, self.end_line(block)))
    }

    /// The value that stands among `parts`, or nothing.
    fn lua_valued(&self, parts: &[u32], depth: u32) -> Expr {
        self.lua_items(parts, depth).into_iter().next().unwrap_or_else(|| Expr::nothing(1, 1))
    }

    /// `targets = values`
    fn lua_stored(&self, id: u32, parts: &[u32], depth: u32) -> Expr {
        let split = parts.iter().position(|part| self.kind(*part) == "=").unwrap_or(parts.len());
        let (targets, values) = parts.split_at(split);
        stored(self.lua_items(targets, depth), self.lua_items(values, depth), self.line(id), self.end_line(id))
    }

    fn lua_routine(&self, id: u32, parts: &[u32], depth: u32) -> Expr {
        let word = parts.first().map_or(&b""[..], |word| self.text(*word));
        let name = self.lua_find(parts, "routine_name").map(|name| self.text(name));
        let params = self.lua_find(parts, "parameters").map_or_else(Vec::new, |params| self.lua_items(&self.children(params), depth));
        routine(word, name, params, self.lua_block(parts, depth), self.line(id), self.end_line(id))
    }

    fn lua_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let items = || self.lua_items(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => Node::Name(String::from_utf8_lossy(self.text(id)).into_owned()),
            "declared_name" => return Expr::declared(self.text(id), line),
            "string" => text(self.text(id)),
            "unary" => {
                let inner = items().pop().unwrap_or_else(|| Expr::nothing(line, line));
                return inner.marked(b"-", line, end);
            }
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "table" => table(items()),
            "named_field" => {
                let key = Expr::declared(parts.first().map_or(&b""[..], |key| self.text(*key)), line);
                return field(vec![key], self.lua_items(&parts[1..], depth).pop(), line, end);
            }
            "keyed_field" => {
                let key = parts.first().map_or_else(Vec::new, |key| self.children(*key));
                return field(self.lua_items(&key, depth), self.lua_items(&parts[1..], depth).pop(), line, end);
            }
            "local_function" | "function_declaration" | "function_expression" => return self.lua_routine(id, &parts, depth),
            "local_declaration" | "expression_statement" => return self.lua_stored(id, &parts, depth),
            "if_statement" => {
                let mut arms = vec![(Some(self.lua_valued(&parts, depth)), self.lua_block(&parts, depth))];
                for part in parts.iter().copied() {
                    let inner = || self.children(part);
                    match self.kind(part) {
                        "elseif_clause" => arms.push((Some(self.lua_valued(&inner(), depth)), self.lua_block(&inner(), depth))),
                        "else_clause" => arms.push((None, self.lua_block(&inner(), depth))),
                        _ => {}
                    }
                }
                Node::Branch(arms)
            }
            "while_statement" => Node::While(Box::new(self.lua_valued(&parts, depth)), Box::new(self.lua_block(&parts, depth))),
            "for_statement" => {
                let head = items();
                let names = parts.iter().filter(|part| self.kind(**part) == "declared_name").count();
                Expr::walked(head, names, self.lua_block(&parts, depth), line)
            }
            "repeat_statement" => {
                let test = self.lua_find(&parts, "until").map(|_| self.lua_valued(&parts, depth));
                Expr::repeated(self.lua_block(&parts, depth), test, line)
            }
            "do_statement" => return self.lua_block(&parts, depth),
            "return_statement" => {
                let values = items();
                let at = parts.get(1).map_or(line, |first| self.line(*first));
                Node::Return((!values.is_empty()).then(|| Box::new(Expr::list(values, false, at, end))))
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }
}
