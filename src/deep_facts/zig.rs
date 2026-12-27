//! Zig off the CST: the tree `src/parser/zig.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/zig_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::zig_record::Writer;
use crate::parser::zig_tree::{
    array, aside, bound, call, captured, choice, contained, declared, entry, fallback, field, handed, listed, literal, made, name, opened, param,
    quoted, routine, stored, switched, tested, within, Arm, Loop, Signature,
};

/// `name:`
fn bare(field: &[u8]) -> &[u8] {
    field.strip_suffix(b":").unwrap_or(field)
}

/// The name in `@"name"`.
fn name_of(word: &[u8]) -> &[u8] {
    word.strip_prefix(b"@\"").and_then(|word| word.strip_suffix(b"\"")).unwrap_or(word)
}

impl Walker<'_> {
    pub(crate) fn run_zig(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.zig_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// What a type or a block holds. The words before a declaration stand
    /// beside it.
    fn zig_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut items, mut shown) = (Vec::new(), false);
        for part in parts.iter().copied() {
            match self.kind(part) {
                "pub" | "export" => shown = true,
                "extern" | "threadlocal" | "string" => {}
                _ if self.children(part).is_empty() => {}
                _ => {
                    items.push(self.zig_nested(part, depth, std::mem::take(&mut shown)));
                }
            }
        }
        items
    }

    fn zig_nested(&self, id: u32, depth: u32, shown: bool) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.zig_expression(id, depth + 1, shown)
    }

    fn zig_value(&self, id: u32, depth: u32) -> Expr {
        self.zig_nested(id, depth, false)
    }

    /// True for all but the words, the operators and the brackets of a shape.
    fn zig_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "identifier" | "field_name" | "number" | "string" | "char_literal" | "true" | "false" | "null" | "undefined"
            | "unreachable" | "anytype" | "anyframe" => true,
            "align_clause" | "addrspace_clause" | "linksection_clause" | "callconv_clause" | "capture" => false,
            _ => !self.children(id).is_empty(),
        }
    }

    /// The values among `parts`, without what separates or encloses them.
    fn zig_values(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.zig_is_value(**part)).map(|part| self.zig_value(*part, depth)).collect()
    }

    fn zig_inside(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.zig_values(&self.children(id), depth)
    }

    fn zig_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn zig_expression(&self, id: u32, depth: u32, shown: bool) -> Expr {
        let (mut chain, mut at) = (Vec::new(), id);
        while matches!(
            self.kind(at),
            "assignment" | "logical_expression" | "comparison" | "catch_expression" | "error_merge" | "bitwise" | "shift" | "arithmetic"
                | "error_union" | "range_expression" | "call" | "index" | "struct_init" | "deref" | "unwrap" | "member"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.zig_operand(at, depth, shown);
        for (at, children) in chain.into_iter().rev() {
            left = self.zig_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn zig_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let (Some(op), Some(last)) = (rest.first().copied(), rest.last().copied()) else { return left };
        match self.kind(id) {
            "call" => call(left, self.zig_inside(last, depth), None, end),
            "index" => Expr::new(Node::Index(Box::new(left), self.zig_inside(last, depth)), line, end),
            "struct_init" => made(left, self.zig_inside(last, depth), end),
            "member" => Expr::member(left, name_of(self.text(last)), self.line(last)),
            "range_expression" => match self.zig_inside(last, depth).pop() {
                Some(right) => Expr::infix(left, right),
                None => left,
            },
            "deref" | "unwrap" => left,
            _ if rest.len() < 2 => left,
            "assignment" if self.text(op) == b"=" => stored(left, self.zig_value(last, depth), line, end),
            "assignment" => Expr::assign(self.text(op), left, self.zig_value(last, depth)),
            "catch_expression" => fallback(left, self.zig_value(last, depth)),
            "logical_expression" if self.kind(op) == "orelse" => fallback(left, self.zig_value(last, depth)),
            _ => Expr::infix(left, self.zig_value(last, depth)),
        }
    }

    /// `|a, *b|`
    fn zig_names(&self, capture: u32) -> Vec<(&[u8], u32)> {
        let items = self.children(capture).into_iter().filter(|item| self.kind(*item) == "capture_item");
        let names = items.filter_map(|item| self.children(item).last().copied());
        names.map(|name| (self.text(name), self.line(name))).collect()
    }

    /// The error that `|a|` names.
    fn zig_failed(&self, capture: u32) -> Expr {
        let line = self.line(capture);
        captured(&self.zig_names(capture), vec![Expr::nothing(line, line)], line)
    }

    /// What an `if` or a loop does, or the value it is.
    fn zig_body(&self, parts: &[u32], depth: u32) -> Expr {
        let found = parts.iter().find(|part| self.zig_is_value(**part) || matches!(self.kind(**part), "block"));
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.zig_value(*body, depth))
    }

    /// `else |a| b`, where `parts` start behind the `else`.
    fn zig_other(&self, parts: &[u32], depth: u32) -> Expr {
        let binds = self.zig_find(parts, "capture").map(|capture| self.zig_failed(capture));
        within(binds, self.zig_body(parts, depth))
    }

    /// The parts of an `if` or a loop before and behind its `else`.
    fn zig_halves(&self, id: u32) -> (Vec<u32>, Vec<u32>) {
        let own = self.children(id);
        match own.iter().position(|part| self.kind(*part) == "else") {
            Some(split) => (own[..split].to_vec(), own[split + 1..].to_vec()),
            None => (own, Vec::new()),
        }
    }

    /// `if (a) |b| c else if (d) e else f`. A chain may have any length.
    fn zig_chosen(&self, id: u32, depth: u32) -> Expr {
        let (mut arms, mut at) = (Vec::new(), id);
        loop {
            let line = self.line(at);
            let (own, other) = self.zig_halves(at);
            let Some(head) = own.iter().position(|part| self.kind(*part) == "paren_expression") else { break };
            let test = Expr::list(self.zig_inside(own[head], depth), false, line, self.end_line(own[head]));
            let names = self.zig_find(&own, "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
            let test = if names.is_empty() { test } else { captured(&names, vec![test], line) };
            arms.push((Some(test), self.zig_body(&own[head + 1..], depth)));
            match other.as_slice() {
                [] => break,
                [next] if matches!(self.kind(*next), "if_statement" | "type_choice") => at = *next,
                _ => {
                    arms.push((None, self.zig_other(&other, depth)));
                    break;
                }
            }
        }
        choice(arms, self.line(id), self.end_line(id))
    }

    /// `while (a) |b| : (c) d else |e| f`, `for (a, b) |c, d| e else f`
    fn zig_turns(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let (own, other) = self.zig_halves(id);
        let other = (!other.is_empty()).then(|| self.zig_other(&other, depth));
        let Some(head) = own.iter().position(|part| self.kind(*part) == "paren_expression") else { return Expr::nothing(line, end) };
        let items = self.zig_inside(own[head], depth);
        let names = self.zig_find(&own, "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
        let (mut last, mut step) = (head, Vec::new());
        if let Some(at) = own.iter().position(|part| self.kind(*part) == ":") {
            last = (at + 1).min(own.len() - 1);
            step = self.zig_inside(own[last], depth);
        }
        let body = self.zig_body(&own[last + 1..], depth);
        if self.kind(id) == "for_statement" {
            let first = if names.is_empty() { aside(items, line) } else { captured(&names, items, line) };
            return Loop { first: Some(first), test: Expr::nothing(line, line), step, body, other }.build(line, end);
        }
        let test = Expr::list(items, false, line, self.end_line(own[head]));
        let test = if names.is_empty() { test } else { captured(&names, vec![test], line) };
        Loop { first: None, test, step, body, other }.build(line, end)
    }

    fn zig_operand(&self, id: u32, depth: u32, shown: bool) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let parts = self.children(id);
        let values = || self.zig_values(&parts, depth);
        let node = match self.kind(id) {
            "identifier" => name(self.text(id)),
            // `a[b: c]`
            "field_name" => name(bare(self.text(id))),
            "unary" => {
                let Some((last, before)) = parts.split_last() else { return Expr::nothing(line, end) };
                let inner = self.zig_value(*last, depth);
                return match self.zig_find(before, "capture") {
                    Some(capture) => within(Some(self.zig_failed(capture)), inner),
                    None => { let end = inner.end; inner.marked(b"", line, end) }
                };
            }
            "argument" => {
                let field = parts.last().filter(|part| self.kind(**part) == "assignment").map(|part| self.children(*part));
                if let Some([key, .., value]) = field.as_deref() {
                    if self.kind(*key) == "enum_literal" {
                        let name = self.children(*key).last().map_or(&b""[..], |name| self.text(*name));
                        return Expr::pair(declared(name, None, line), self.zig_value(*value, depth));
                    }
                }
                // `(-> T)`: the type of what assembly results in.
                let result = parts.first().is_some_and(|part| self.kind(*part) == "->");
                return parts.last().filter(|_| !result).map_or_else(|| Expr::nothing(line, end), |inner| self.zig_value(*inner, depth));
            }
            "paren_expression" => return Expr::list(values(), false, line, end),
            "expression_statement" => return listed(values(), line, end),
            "enum_literal" => {
                let Some(name) = parts.last() else { return Expr::nothing(line, end) };
                return literal(name_of(self.text(*name)), self.line(*name));
            }
            "struct_literal" => Node::Merge(parts.last().map_or_else(Vec::new, |body| self.zig_inside(*body, depth))),
            "block" => Node::Body(self.zig_items(&parts, depth)),
            "array_literal" => {
                let sizes = parts.first().and_then(|sizes| self.child_of_kind(*sizes, "array_items"));
                let sizes = sizes.map_or_else(Vec::new, |sizes| self.zig_inside(sizes, depth));
                let of = self.zig_find(&parts, "type_suffix").and_then(|of| self.children(of).last().copied());
                let of = of.map_or_else(|| Expr::nothing(line, line), |of| self.zig_value(of, depth));
                return array(of, sizes, line, end);
            }
            "builtin_call" => {
                let Some((callee, args)) = parts.split_first() else { return Expr::nothing(line, end) };
                let of = self.children(*callee).last().map_or(&b""[..], |name| self.text(*name));
                let callee = Expr::new(Node::Name(format!("@{}", String::from_utf8_lossy(of))), line, line);
                let args = args.first().copied();
                let path = args.and_then(|args| self.children(args).get(1).copied()).and_then(|path| quoted(self.text(path)));
                return call(callee, args.map_or_else(Vec::new, |args| self.zig_inside(args, depth)), path, end);
            }
            "container_declaration" => {
                let given = self.zig_find(&parts, "paren_expression").map_or_else(Vec::new, |given| self.zig_inside(given, depth));
                return match self.zig_find(&parts, "container_body") {
                    Some(body) => contained(given, self.zig_items(&self.children(body), depth), line, end),
                    None => aside(given, line),
                };
            }
            "fn_declaration" => return self.zig_routine(&parts, shown, line, end, depth),
            "var_declaration" => return self.zig_variable(&parts, shown, line, end, depth),
            "comptime_declaration" => return parts.last().map_or_else(|| Expr::nothing(line, end), |inner| self.zig_nested(*inner, depth, shown)),
            "labeled_statement" => return parts.last().map_or_else(|| Expr::nothing(line, end), |inner| self.zig_value(*inner, depth)),
            "field_declaration" => {
                let name = parts.first().map_or(&b""[..], |name| bare(self.text(*name)));
                let mut values = self.zig_values(&parts[1..], depth).into_iter();
                let of = values.next();
                return field(name, of, values.next(), line, end);
            }
            "container_expr_item" => {
                let mut values = values().into_iter();
                let of = values.next().unwrap_or_else(|| Expr::nothing(line, end));
                return entry(of, values.next(), line);
            }
            "usingnamespace_declaration" => {
                return opened(values().pop().unwrap_or_else(|| Expr::nothing(line, end)), line, end);
            }
            "test_declaration" => {
                let named: Vec<&[u8]> = parts.iter().filter(|part| matches!(self.kind(**part), "string" | "identifier" | ".")).map(|part| self.text(*part)).collect();
                let body = self.zig_find(&parts, "block").map_or_else(|| Expr::nothing(line, line), |body| self.zig_value(body, depth));
                return tested(&named.concat(), body, line, end);
            }
            "if_statement" | "type_choice" => return self.zig_chosen(id, depth),
            "while_statement" | "for_statement" => return self.zig_turns(id, depth),
            "switch_statement" => return self.zig_switched(&parts, line, end, depth),
            "defer_statement" => {
                let Some((inner, before)) = parts.split_last() else { return Expr::nothing(line, end) };
                let inner = self.zig_value(*inner, depth);
                if self.zig_find(before, "errdefer").is_none() {
                    return inner;
                }
                let binds = self.zig_find(before, "capture").map(|capture| self.zig_failed(capture));
                Node::Branch(vec![(None, within(binds, inner))])
            }
            "return_statement" => Node::Return(values().pop().map(Box::new)),
            "break_statement" | "continue_statement" => {
                let label = parts.iter().position(|part| self.kind(*part) == ":").map_or(1, |at| at + 2);
                match self.zig_values(parts.get(label..).unwrap_or_default(), depth).pop() {
                    Some(value) => return handed(value),
                    None => Node::Constant,
                }
            }
            "asm_expr" => Node::Merge(self.zig_assembly(id, depth)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `const a: b = c;`, `const a, var b = c;`
    fn zig_variable(&self, parts: &[u32], shown: bool, line: u32, end: u32, depth: u32) -> Expr {
        let split = parts.iter().position(|part| self.kind(*part) == "=").unwrap_or(parts.len());
        let mut targets = Vec::new();
        for target in parts[..split].split(|part| self.kind(*part) == ",") {
            let mut named = target.iter().copied().filter(|part| self.zig_is_value(*part) || self.kind(*part) == "label_name");
            let Some(name) = named.next() else { continue };
            targets.push(match self.kind(name) {
                "identifier" | "field_name" | "label_name" => {
                    let of = named.next().map(|of| self.zig_value(of, depth));
                    declared(bare(self.text(name)), of, self.line(name))
                }
                _ => self.zig_value(name, depth),
            });
        }
        let value = self.zig_values(&parts[split..], depth).pop();
        bound(targets, value, shown, line, end)
    }

    /// `fn name(params) result { ... }`
    fn zig_routine(&self, parts: &[u32], shown: bool, line: u32, end: u32, depth: u32) -> Expr {
        let name = self.zig_find(parts, "identifier").map_or(&b""[..], |name| self.text(name));
        let at = parts.iter().position(|part| self.kind(*part) == "parameters").unwrap_or(parts.len() - 1);
        let body = parts.last().copied().filter(|body| self.kind(*body) == "block");
        let params = self.children(parts[at]).into_iter().filter(|part| self.kind(*part) == "parameter").filter_map(|part| {
            let inner = self.children(part);
            let mut values = inner.iter().copied().filter(|part| self.zig_is_value(*part));
            let first = values.next()?;
            match (self.kind(first), values.next()) {
                ("field_name", Some(of)) => Some(param(bare(self.text(first)), self.zig_value(of, depth), self.line(first))),
                _ => Some(self.zig_value(first, depth)),
            }
        });
        let params = params.collect();
        let between = &parts[at + 1..parts.len() - usize::from(body.is_some())];
        let result = self.zig_values(between, depth).into_iter().next();
        let body = body.map(|body| self.zig_value(body, depth));
        routine(name, Signature { params, result }, body, shown, line, end)
    }

    /// `switch (a) { b, c...d => |e| f, else => g }`
    fn zig_switched(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let of = self.zig_find(parts, "paren_expression").map_or_else(|| Expr::nothing(line, line), |of| self.zig_value(of, depth));
        let cases = self.zig_find(parts, "switch_body").map_or_else(Vec::new, |body| self.children(body));
        let cases = cases.into_iter().filter(|case| self.kind(*case) == "switch_case").map(|case| {
            let inner = self.children(case);
            let split = inner.iter().position(|part| self.kind(*part) == "=>").unwrap_or(inner.len());
            let items = inner[..split].iter().filter(|item| self.kind(**item) == "switch_item");
            let values = items.flat_map(|item| {
                let mut sides = self.zig_inside(*item, depth).into_iter();
                let first = sides.next();
                match (first, sides.next()) {
                    (Some(first), Some(last)) => Some(Expr::infix(first, last)),
                    (first, _) => first,
                }
            });
            let values = values.collect();
            let names = self.zig_find(&inner[split..], "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
            let body = self.zig_body(&inner[split..], depth);
            Arm { values, names, body, line: self.line(case) }
        });
        switched(of, cases.collect(), line, end)
    }

    /// What stands in the inner brackets of `asm (...)`.
    fn zig_assembly(&self, id: u32, depth: u32) -> Vec<Expr> {
        let (mut items, mut open) = (Vec::new(), self.children(id));
        open.reverse();
        while let Some(part) = open.pop() {
            match self.kind(part) {
                "call_arguments" | "paren_expression" => items.append(&mut self.zig_inside(part, depth)),
                _ => open.extend(self.children(part).into_iter().rev()),
            }
        }
        items
    }
}
