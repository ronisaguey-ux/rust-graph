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
            let items = self.zig_items_of(self.stack[0].node, 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn zig_has_children(&self, id: u32) -> bool {
        self.node(id).first_child != NONE
    }

    #[inline]
    fn zig_first_child(&self, id: u32) -> Option<u32> {
        let child = self.node(id).first_child;
        (child != NONE).then_some(child)
    }

    #[inline]
    fn zig_children(&self, id: u32) -> impl Iterator<Item = u32> + '_ {
        let mut next = self.node(id).first_child;
        std::iter::from_fn(move || {
            if next == NONE {
                None
            } else {
                let cur = next;
                next = self.node(cur).next_sibling;
                Some(cur)
            }
        })
    }

    #[inline]
    fn zig_last_child(&self, id: u32) -> Option<u32> {
        self.zig_children(id).last()
    }

    /// `(start_line, end_line)` using one binary search when the node stays on one line.
    #[inline]
    fn zig_lines(&self, id: u32) -> (u32, u32) {
        let node = self.node(id);
        let line = self.line_of(node.start);
        let end_off = node.end.saturating_sub(1);
        let end = if end_off >= node.start
            && self.line_starts.get(line as usize).is_none_or(|&next| end_off < next)
        {
            line
        } else {
            self.line_of(end_off)
        };
        (line, end)
    }

    /// What a type or a block holds. The words before a declaration stand
    /// beside it.
    fn zig_items_of(&self, id: u32, depth: u32) -> Vec<Expr> {
        let (mut items, mut shown) = (Vec::new(), false);
        for part in self.zig_children(id) {
            match self.kind(part) {
                "pub" | "export" => shown = true,
                "extern" | "threadlocal" | "string" => {}
                _ if !self.zig_has_children(part) => {}
                _ => {
                    items.push(self.zig_nested(part, depth, std::mem::take(&mut shown)));
                }
            }
        }
        items
    }

    fn zig_nested(&self, id: u32, depth: u32, shown: bool) -> Expr {
        if depth >= MAX_DEPTH {
            let (line, end) = self.zig_lines(id);
            return Expr::nothing(line, end);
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
            _ => self.zig_has_children(id),
        }
    }

    /// The values among `parts`, without what separates or encloses them.
    fn zig_values(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        parts.iter().filter(|part| self.zig_is_value(**part)).map(|part| self.zig_value(*part, depth)).collect()
    }

    fn zig_inside(&self, id: u32, depth: u32) -> Vec<Expr> {
        self.zig_children(id).filter(|&part| self.zig_is_value(part)).map(|part| self.zig_value(part, depth)).collect()
    }

    fn zig_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn zig_expression(&self, id: u32, depth: u32, shown: bool) -> Expr {
        let mut inline = [0u32; 8];
        let mut len = 0usize;
        let mut overflow = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "assignment" | "logical_expression" | "comparison" | "catch_expression" | "error_merge" | "bitwise" | "shift" | "arithmetic"
                | "error_union" | "range_expression" | "call" | "index" | "struct_init" | "deref" | "unwrap" | "member"
        ) {
            let Some(first) = self.zig_first_child(at) else { break };
            if len < inline.len() {
                inline[len] = at;
                len += 1;
            } else {
                overflow.push(at);
            }
            at = first;
        }
        let mut left = self.zig_operand(at, depth, shown);
        for &at in overflow.iter().rev() {
            left = self.zig_step(left, at, depth);
        }
        for &at in inline[..len].iter().rev() {
            left = self.zig_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn zig_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        if first == NONE {
            return left;
        }
        let op = self.node(first).next_sibling;
        if op == NONE {
            return left;
        }
        let mut last = op;
        let mut next = self.node(op).next_sibling;
        let has_two = next != NONE;
        while next != NONE {
            last = next;
            next = self.node(next).next_sibling;
        }
        let line = left.line;
        match self.kind(id) {
            "call" => call(left, self.zig_inside(last, depth), None, self.end_line(id)),
            "index" => Expr::new(Node::Index(Box::new(left), self.zig_inside(last, depth)), line, self.end_line(id)),
            "struct_init" => made(left, self.zig_inside(last, depth), self.end_line(id)),
            "member" => Expr::member(left, name_of(self.text(last)), self.line(last)),
            "range_expression" => match self.zig_children(last).filter(|&part| self.zig_is_value(part)).last() {
                Some(right) => Expr::infix(left, self.zig_value(right, depth)),
                None => left,
            },
            "deref" | "unwrap" => left,
            _ if !has_two => left,
            "assignment" if self.text(op) == b"=" => stored(left, self.zig_value(last, depth), line, self.end_line(id)),
            "assignment" => Expr::assign(self.text(op), left, self.zig_value(last, depth)),
            "catch_expression" => fallback(left, self.zig_value(last, depth)),
            "logical_expression" if self.kind(op) == "orelse" => fallback(left, self.zig_value(last, depth)),
            _ => Expr::infix(left, self.zig_value(last, depth)),
        }
    }

    /// `|a, *b|`
    fn zig_names(&self, capture: u32) -> Vec<(&[u8], u32)> {
        self.zig_children(capture)
            .filter(|&item| self.kind(item) == "capture_item")
            .filter_map(|item| self.zig_last_child(item))
            .map(|name| (self.text(name), self.line(name)))
            .collect()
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

    /// `if (a) |b| c else if (d) e else f`. A chain may have any length.
    fn zig_chosen(&self, id: u32, depth: u32) -> Expr {
        let (mut arms, mut at, mut buf) = (Vec::new(), id, Vec::new());
        loop {
            let line = self.line(at);
            buf.clear();
            buf.extend(self.zig_children(at));
            let (own, other) = match buf.iter().position(|&part| self.kind(part) == "else") {
                Some(split) => (&buf[..split], &buf[split + 1..]),
                None => (buf.as_slice(), &[][..]),
            };
            let Some(head) = own.iter().position(|&part| self.kind(part) == "paren_expression") else { break };
            let test = Expr::list(self.zig_inside(own[head], depth), false, line, self.end_line(own[head]));
            let names = self.zig_find(own, "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
            let test = if names.is_empty() { test } else { captured(&names, vec![test], line) };
            arms.push((Some(test), self.zig_body(&own[head + 1..], depth)));
            match other {
                [] => break,
                [next] if matches!(self.kind(*next), "if_statement" | "type_choice") => at = *next,
                _ => {
                    arms.push((None, self.zig_other(other, depth)));
                    break;
                }
            }
        }
        let (line, end) = self.zig_lines(id);
        choice(arms, line, end)
    }

    /// `while (a) |b| : (c) d else |e| f`, `for (a, b) |c, d| e else f`
    fn zig_turns(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = self.zig_lines(id);
        let all = self.children(id);
        let (own, other) = match all.iter().position(|&part| self.kind(part) == "else") {
            Some(split) => (&all[..split], &all[split + 1..]),
            None => (all.as_slice(), &[][..]),
        };
        let other = (!other.is_empty()).then(|| self.zig_other(other, depth));
        let Some(head) = own.iter().position(|&part| self.kind(part) == "paren_expression") else { return Expr::nothing(line, end) };
        let items = self.zig_inside(own[head], depth);
        let names = self.zig_find(own, "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
        let (mut last, mut step) = (head, Vec::new());
        if let Some(at) = own.iter().position(|&part| self.kind(part) == ":") {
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
        let (line, end) = self.zig_lines(id);
        let node = match self.kind(id) {
            "identifier" => name(self.text(id)),
            // `a[b: c]`
            "field_name" => name(bare(self.text(id))),
            "unary" => {
                let mut capture = None;
                let mut last = None;
                for child in self.zig_children(id) {
                    if let Some(prev) = last {
                        if capture.is_none() && self.kind(prev) == "capture" {
                            capture = Some(prev);
                        }
                    }
                    last = Some(child);
                }
                let Some(last) = last else { return Expr::nothing(line, end) };
                let inner = self.zig_value(last, depth);
                return match capture {
                    Some(capture) => within(Some(self.zig_failed(capture)), inner),
                    None => {
                        let end = inner.end;
                        inner.marked(b"", line, end)
                    }
                };
            }
            "argument" => {
                let first = self.zig_first_child(id);
                let last = self.zig_last_child(id);
                if let Some(assign) = last.filter(|&part| self.kind(part) == "assignment") {
                    if let Some(key) = self.zig_first_child(assign) {
                        if self.kind(key) == "enum_literal" {
                            if let Some(value) = self.zig_last_child(assign).filter(|&value| value != key) {
                                let name = self.zig_last_child(key).map_or(&b""[..], |name| self.text(name));
                                return Expr::pair(declared(name, None, line), self.zig_value(value, depth));
                            }
                        }
                    }
                }
                // `(-> T)`: the type of what assembly results in.
                let result = first.is_some_and(|part| self.kind(part) == "->");
                return last.filter(|_| !result).map_or_else(|| Expr::nothing(line, end), |inner| self.zig_value(inner, depth));
            }
            "paren_expression" => return Expr::list(self.zig_inside(id, depth), false, line, end),
            "expression_statement" => return listed(self.zig_inside(id, depth), line, end),
            "enum_literal" => {
                let Some(name) = self.zig_last_child(id) else { return Expr::nothing(line, end) };
                return literal(name_of(self.text(name)), self.line(name));
            }
            "struct_literal" => Node::Merge(self.zig_last_child(id).map_or_else(Vec::new, |body| self.zig_inside(body, depth))),
            "block" => Node::Body(self.zig_items_of(id, depth)),
            "array_literal" => {
                let sizes = self.zig_first_child(id).and_then(|sizes| self.child_of_kind(sizes, "array_items"));
                let sizes = sizes.map_or_else(Vec::new, |sizes| self.zig_inside(sizes, depth));
                let of = self.child_of_kind(id, "type_suffix").and_then(|of| self.zig_last_child(of));
                let of = of.map_or_else(|| Expr::nothing(line, line), |of| self.zig_value(of, depth));
                return array(of, sizes, line, end);
            }
            "builtin_call" => {
                let mut ch = self.zig_children(id);
                let Some(callee) = ch.next() else { return Expr::nothing(line, end) };
                let of = self.zig_last_child(callee).map_or(&b""[..], |name| self.text(name));
                let mut callee_name = String::with_capacity(1 + of.len());
                callee_name.push('@');
                callee_name.push_str(&String::from_utf8_lossy(of));
                let callee = Expr::new(Node::Name(callee_name), line, line);
                let args = ch.next();
                let path = (of == b"import")
                    .then(|| args.and_then(|args| self.zig_children(args).nth(1)).and_then(|path| quoted(self.text(path))))
                    .flatten();
                return call(callee, args.map_or_else(Vec::new, |args| self.zig_inside(args, depth)), path, end);
            }
            "container_declaration" => {
                let given = self.child_of_kind(id, "paren_expression").map_or_else(Vec::new, |given| self.zig_inside(given, depth));
                return match self.child_of_kind(id, "container_body") {
                    Some(body) => contained(given, self.zig_items_of(body, depth), line, end),
                    None => aside(given, line),
                };
            }
            "fn_declaration" => {
                let parts = self.children(id);
                return self.zig_routine(&parts, shown, line, end, depth);
            }
            "var_declaration" => {
                let parts = self.children(id);
                return self.zig_variable(&parts, shown, line, end, depth);
            }
            "comptime_declaration" => return self.zig_last_child(id).map_or_else(|| Expr::nothing(line, end), |inner| self.zig_nested(inner, depth, shown)),
            "labeled_statement" => return self.zig_last_child(id).map_or_else(|| Expr::nothing(line, end), |inner| self.zig_value(inner, depth)),
            "field_declaration" => {
                let mut ch = self.zig_children(id);
                let name = ch.next().map_or(&b""[..], |name| bare(self.text(name)));
                let mut values = ch.filter(|&part| self.zig_is_value(part)).map(|part| self.zig_value(part, depth));
                let of = values.next();
                return field(name, of, values.next(), line, end);
            }
            "container_expr_item" => {
                let mut values = self.zig_children(id).filter(|&part| self.zig_is_value(part)).map(|part| self.zig_value(part, depth));
                let of = values.next().unwrap_or_else(|| Expr::nothing(line, end));
                return entry(of, values.next(), line);
            }
            "usingnamespace_declaration" => {
                let val = self.zig_children(id).filter(|&part| self.zig_is_value(part)).last();
                return opened(val.map_or_else(|| Expr::nothing(line, end), |part| self.zig_value(part, depth)), line, end);
            }
            "test_declaration" => {
                let mut named = Vec::new();
                let mut body = None;
                for part in self.zig_children(id) {
                    match self.kind(part) {
                        "string" | "identifier" | "." => named.extend_from_slice(self.text(part)),
                        "block" if body.is_none() => body = Some(part),
                        _ => {}
                    }
                }
                let body = body.map_or_else(|| Expr::nothing(line, line), |body| self.zig_value(body, depth));
                return tested(&named, body, line, end);
            }
            "if_statement" | "type_choice" => return self.zig_chosen(id, depth),
            "while_statement" | "for_statement" => return self.zig_turns(id, depth),
            "switch_statement" => return self.zig_switched(id, line, end, depth),
            "defer_statement" => {
                let mut errdefer = false;
                let mut capture = None;
                let mut last = None;
                for child in self.zig_children(id) {
                    if let Some(prev) = last {
                        match self.kind(prev) {
                            "errdefer" => errdefer = true,
                            "capture" if capture.is_none() => capture = Some(prev),
                            _ => {}
                        }
                    }
                    last = Some(child);
                }
                let Some(inner) = last else { return Expr::nothing(line, end) };
                let inner = self.zig_value(inner, depth);
                if !errdefer {
                    return inner;
                }
                let binds = capture.map(|capture| self.zig_failed(capture));
                Node::Branch(vec![(None, within(binds, inner))])
            }
            "return_statement" => {
                let val = self.zig_children(id).filter(|&part| self.zig_is_value(part)).last();
                Node::Return(val.map(|part| Box::new(self.zig_value(part, depth))))
            }
            "break_statement" | "continue_statement" => {
                let mut ch = self.zig_children(id);
                let _kw = ch.next();
                let mut val = None;
                while let Some(part) = ch.next() {
                    if self.kind(part) == ":" {
                        let _label = ch.next();
                        val = None;
                    } else if self.zig_is_value(part) {
                        val = Some(part);
                    }
                }
                match val {
                    Some(value) => return handed(self.zig_value(value, depth)),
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
        let params = self.zig_children(parts[at]).filter(|&part| self.kind(part) == "parameter").filter_map(|part| {
            let mut values = self.zig_children(part).filter(|&part| self.zig_is_value(part) || self.kind(part) == "label_name");
            let first = values.next()?;
            match (self.kind(first), values.next()) {
                ("field_name" | "label_name", Some(of)) => Some(param(bare(self.text(first)), self.zig_value(of, depth), self.line(first))),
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
    fn zig_switched(&self, id: u32, line: u32, end: u32, depth: u32) -> Expr {
        let of = self.child_of_kind(id, "paren_expression").map_or_else(|| Expr::nothing(line, line), |of| self.zig_value(of, depth));
        let Some(body) = self.child_of_kind(id, "switch_body") else {
            return switched(of, Vec::new(), line, end);
        };
        let mut inner = Vec::new();
        let mut cases = Vec::new();
        for case in self.zig_children(body) {
            if self.kind(case) != "switch_case" {
                continue;
            }
            inner.clear();
            inner.extend(self.zig_children(case));
            let split = inner.iter().position(|part| self.kind(*part) == "=>").unwrap_or(inner.len());
            let values = inner[..split]
                .iter()
                .filter(|item| self.kind(**item) == "switch_item")
                .flat_map(|item| {
                    let mut sides = self.zig_inside(*item, depth).into_iter();
                    let first = sides.next();
                    match (first, sides.next()) {
                        (Some(first), Some(last)) => Some(Expr::infix(first, last)),
                        (first, _) => first,
                    }
                })
                .collect();
            let names = self.zig_find(&inner[split..], "capture").map_or_else(Vec::new, |capture| self.zig_names(capture));
            let body = self.zig_body(&inner[split..], depth);
            cases.push(Arm { values, names, body, line: self.line(case) });
        }
        switched(of, cases, line, end)
    }

    /// What stands in the inner brackets of `asm (...)`.
    fn zig_assembly(&self, id: u32, depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        let mut open: Vec<u32> = self.zig_children(id).collect();
        open.reverse();
        while let Some(part) = open.pop() {
            match self.kind(part) {
                "call_arguments" | "paren_expression" => items.append(&mut self.zig_inside(part, depth)),
                _ => {
                    let start = open.len();
                    open.extend(self.zig_children(part));
                    open[start..].reverse();
                }
            }
        }
        items
    }
}
