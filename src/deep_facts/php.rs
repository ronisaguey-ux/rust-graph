//! PHP off the CST: the tree `src/parser/php.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/php_record.rs`, for both readers.

use super::*;
use crate::parser::d_tree::{Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::php_record::Writer;
use crate::parser::php_tree::{
    argument, assign, branches, callee, declared, handler, header, hooked, imported, included, infix, is_shown, item, made, mark_shown, matched, member, name,
    namespace, parameter, prefixed, property, reference, routine, string, thrown, traits, typed, walked, Arm, Code, Hook, Key,
};

impl Walker<'_> {
    pub(crate) fn run_php(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.php_items(&self.children(self.stack[0].node), 0);
            Writer::write(self, &Expr::body(items, 1, line));
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn php_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(self.kind(at), "assignment" | "pair" | "binary" | "conditional" | "update" | "member" | "call" | "index") {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let is_variable = self.kind(at) == "variable_name";
        let mut left = self.php_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            if self.kind(at) == "call" {
                left = callee(left, is_variable);
            }
            left = self.php_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator, a bracket or a name after it adds.
    fn php_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let op = self.text(rest[0]);
        let inner = || self.php_items(&self.children(last), depth);
        match self.kind(id) {
            "assignment" if rest.len() > 1 => assign(op, left, self.php_nested(last, depth)),
            "pair" if rest.len() > 1 => Expr::pair(left, self.php_nested(last, depth)),
            "binary" if rest.len() > 1 => infix(op, left, self.php_nested(last, depth)),
            "conditional" => match self.php_items(rest, depth) {
                mut sides if sides.len() == 2 => {
                    let other = sides.remove(1);
                    Expr::choice(left, sides.remove(0), other)
                }
                _ => left,
            },
            "update" => left.marked(op, line, end),
            "member" => match self.php_key(last, depth) {
                Some(key) => member(left, op, key, end),
                None => left,
            },
            "call" => Expr::call(left, inner(), end),
            "index" => Expr::new(Node::Index(Box::new(left), inner()), line, end),
            _ => left,
        }
    }

    /// What stands behind a `->` or a `::`.
    fn php_key(&self, id: u32, depth: u32) -> Option<Key<'_>> {
        let (mut at, mut computed) = (id, 0);
        while self.kind(at) == "variable_key" {
            let mut last = NONE;
            let mut child = self.node(at).first_child;
            while child != NONE {
                last = child;
                child = self.node(child).next_sibling;
            }
            if last == NONE {
                return None;
            }
            at = last;
            computed += 1;
        }
        let key = match self.kind(at) {
            "name" | "variable_name" => Key::Word(self.text(at), self.line(at)),
            "parenthesized_expression" => Key::Code(self.php_items(&self.children(at), depth)),
            _ => return None,
        };
        Some((0..computed).fold(key, |key, _| key.computed()))
    }

    fn php_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.php_expression(id, depth + 1)
    }

    /// The values and the statements among `parts`, without what separates or
    /// encloses them. The words before a function say who can use it; an
    /// attribute declares it and does not run.
    fn php_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        self.php_items_inner(parts, depth, false)
    }

    fn php_items_inner(&self, parts: &[u32], depth: u32, skip_attrs: bool) -> Vec<Expr> {
        let (mut items, mut modifiers) = (Vec::new(), Vec::new());
        for part in parts.iter().copied() {
            let kind = self.kind(part);
            if skip_attrs && kind == "attributes" {
                continue;
            }
            match kind {
                "modifier" => modifiers.push(self.text(part)),
                "attributes" => {}
                _ if self.php_is_value(part) => {
                    let item = mark_shown(self.php_nested(part, depth), kind == "function_declaration" && is_shown(&modifiers));
                    items.push(item);
                    modifiers.clear();
                }
                _ => {}
            }
        }
        items
    }

    /// True for all but the words, the operators and the brackets of a shape.
    #[inline]
    fn php_is_value(&self, id: u32) -> bool {
        match self.kind(id) {
            "name" | "variable_name" | "constant" | "string" | "declared_name" => true,
            _ => self.node(id).first_child != NONE,
        }
    }

    /// The items of a bracket, where attributes say nothing that runs.
    fn php_plain(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        self.php_items_inner(parts, depth, true)
    }

    fn php_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().find(|part| self.kind(**part) == kind).copied()
    }

    /// The items of the bracket `kind` among `parts`, if it is there.
    fn php_inside(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.php_find(parts, kind).map(|found| self.php_plain(&self.children(found), depth))
    }

    /// The statements of the block `kind` among `parts`, if it is there.
    fn php_block(&self, parts: &[u32], kind: &str, depth: u32) -> Option<Vec<Expr>> {
        self.php_find(parts, kind).map(|found| self.php_items(&self.children(found), depth))
    }

    /// The last of `parts` if it is a value.
    fn php_last(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        parts
            .iter()
            .rev()
            .copied()
            .find(|&part| self.kind(part) != "attributes" && self.php_is_value(part))
            .map(|part| self.php_nested(part, depth))
    }

    /// What an `if` or its like tests.
    fn php_test(&self, parts: &[u32], depth: u32) -> Expr {
        let Some(head) = self.php_find(parts, "head") else {
            return Expr::list(Vec::new(), false, 1, 1);
        };
        let (line, end) = (self.line(head), self.end_line(head));
        Expr::list(self.php_plain(&self.children(head), depth), false, line, end)
    }

    /// The parts of the head of a loop, between each `;` or `as`.
    fn php_head(&self, parts: &[u32], depth: u32) -> Vec<Vec<Expr>> {
        let head = self.php_find(parts, "head").map_or_else(Vec::new, |head| self.children(head));
        head.split(|part| matches!(self.kind(*part), "as" | "line_end")).map(|part| self.php_plain(part, depth)).collect()
    }

    /// The statement that a clause holds: the last of `parts`, if it is one.
    fn php_body(&self, parts: &[u32], depth: u32) -> Expr {
        let other = |kind: &str| matches!(kind, "head" | "attributes" | "case_label" | "default_label" | "elseif_clause" | "else_clause");
        let found = parts.iter().skip(1).rfind(|part| !other(self.kind(**part)) && self.php_is_value(**part));
        let line = parts.first().map_or(1, |first| self.line(*first));
        found.map_or_else(|| Expr::nothing(line, line), |body| self.php_nested(*body, depth))
    }

    /// The braces among `parts`, or what stands for them behind a `:`.
    fn php_braced(&self, parts: &[u32], depth: u32) -> Expr {
        let block = self.php_find(parts, "block").or_else(|| self.php_find(parts, "colon_block"));
        let Some(block) = block else { return Expr::body(Vec::new(), 1, 1) };
        Expr::body(self.php_items(&self.children(block), depth), self.line(block), self.end_line(block))
    }

    fn php_branches(&self, parts: &[u32], depth: u32) -> Node {
        let mut arms = vec![(Some(self.php_test(parts, depth)), self.php_body(parts, depth))];
        for part in parts.iter().copied() {
            match self.kind(part) {
                "elseif_clause" => {
                    let inner = self.children(part);
                    arms.push((Some(self.php_test(&inner, depth)), self.php_body(&inner, depth)));
                }
                "else_clause" => {
                    let inner = self.children(part);
                    arms.push((None, self.php_body(&inner, depth)));
                }
                _ => {}
            }
        }
        branches(arms)
    }

    /// The value after `=>`.
    fn php_value(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        let arrow = parts.iter().position(|part| self.kind(*part) == "=>")?;
        self.php_last(&parts[arrow + 1..], depth)
    }

    /// What a function does: a block, or the value after `=>`.
    fn php_code(&self, parts: &[u32], depth: u32) -> Option<Code> {
        let value = || self.php_value(parts, depth).map(Code::Value);
        self.php_block(parts, "block", depth).map(Code::Block).or_else(value)
    }

    /// The `: ReturnType` modifier of a function declaration, if present.
    fn php_return_type(&self, parts: &[u32]) -> Option<&[u8]> {
        let mut ret = None;
        for &part in parts {
            if self.kind(part) == "modifier" {
                if let Some(ty) = self.text(part).strip_prefix(b":") {
                    ret = Some(ty);
                }
            }
        }
        ret
    }

    fn php_params(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let (mut params, mut modifiers) = (Vec::new(), Vec::new());
        let found = self.php_find(parts, "parameters").map_or_else(Vec::new, |found| self.children(found));
        for part in found {
            match self.kind(part) {
                "modifier" => modifiers.push(self.text(part)),
                "hooks" => hooked(&mut params, self.php_hooks(part, depth)),
                "attributes" => {}
                _ if self.php_is_value(part) => {
                    params.push(parameter(&modifiers, self.php_nested(part, depth)));
                    modifiers.clear();
                }
                _ => {}
            }
        }
        params
    }

    fn php_hooks(&self, id: u32, depth: u32) -> Vec<Hook<'_>> {
        let hooks = self.children(id).into_iter().filter(|hook| self.kind(*hook) == "hook" && depth < MAX_DEPTH);
        let read = |hook: u32| {
            let parts = self.children(hook);
            let word = parts.first().map_or(&b""[..], |word| self.text(*word));
            let (params, code) = (self.php_params(&parts, depth + 1), self.php_code(&parts, depth + 1));
            Hook { word, params, code, line: self.line(hook), end: self.end_line(hook) }
        };
        hooks.map(read).collect()
    }

    /// `extends A implements B, C`
    fn php_bases(&self, parts: &[u32]) -> Vec<Expr> {
        let mut out = Vec::new();
        for &part in parts {
            if self.kind(part) == "bases" {
                let mut child = self.node(part).first_child;
                while child != NONE {
                    if self.kind(child) == "type" {
                        out.push(name(self.text(child), self.line(child)));
                    }
                    child = self.node(child).next_sibling;
                }
            }
        }
        out
    }

    fn php_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let kind = self.kind(id);
        match kind {
            "name" | "variable_name" => return name(self.text(id), line),
            "declared_name" => return declared(self.text(id), line),
            "string" => return Expr::new(string(self.text(id)), line, end),
            "constant" => return Expr::new(Node::Constant, line, end),
            "use_declaration" => return Expr::new(imported(self.text(id)), line, end),
            "trait_use" => return Expr::new(traits(self.text(id)), line, end),
            _ => {}
        }
        let parts = self.children(id);
        let items = || self.php_plain(&parts, depth);
        let inside = |kind: &str| self.php_inside(&parts, kind, depth);
        let word = |kind: &str| self.php_find(&parts, kind).map(|word| self.text(word));
        let first = parts.first().map_or(&b""[..], |first| self.text(*first));
        let node = match kind {
            "gstring" => Node::Merge(self.php_pieces(&parts, depth)),
            "unary" => {
                let inner = self.php_last(&parts[1..], depth).unwrap_or_else(|| Expr::nothing(line, end));
                return prefixed(first, inner, line, end);
            }
            "declaration" => {
                let word = self.php_find(&parts, "declared_name");
                return typed(first, word.map(|word| self.text(word)), line, word.map_or(end, |word| self.line(word)));
            }
            "argument" => return argument(first, self.php_last(&parts[1..], depth), line),
            "function_declaration" => {
                return routine(
                    word("function_name"),
                    self.php_params(&parts, depth),
                    self.php_return_type(&parts),
                    self.php_code(&parts, depth),
                    line,
                    end,
                );
            }
            "function_expression" | "arrow_function" => return routine(None, self.php_params(&parts, depth), None, self.php_code(&parts, depth), line, end),
            "match_expression" => return matched(self.php_test(&parts, depth), self.php_arms(&parts, depth), line, end),
            "throw_expression" => return thrown(self.php_last(&parts, depth), line, end),
            "include_expression" => return included(self.php_last(&parts, depth), line, end),
            "new_expression" => return self.php_instance(&parts, line, end, depth),
            "attributes" => return Expr::nothing(line, end),
            "parenthesized_expression" => return Expr::list(items(), false, line, end),
            "echo_statement" | "static_statement" | "const_declaration" => return Expr::list(items(), true, line, end),
            "expression_statement" | "property_declaration" => {
                let hooks = self.php_find(&parts, "hooks");
                if let Some(hooks_id) = hooks {
                    let values: Vec<u32> = parts.iter().copied().filter(|part| *part != hooks_id).collect();
                    let hooks = self.php_hooks(hooks_id, depth);
                    return property(self.php_plain(&values, depth), hooks, line, end);
                }
                return property(self.php_plain(&parts, depth), Vec::new(), line, end);
            }
            "unset_statement" => return Expr::call(name(b"unset", line), inside("call_arguments").unwrap_or_default(), end),
            "list" | "yield_expression" => Node::Merge(items()),
            "namespace_declaration" => {
                let of = std::iter::once(namespace(first, line));
                return Expr::body(of.chain(self.php_block(&parts, "block", depth).unwrap_or_default()).collect(), line, end);
            }
            "use_declaration" | "trait_use" => unreachable!(),
            "class_declaration" | "interface_declaration" | "trait_declaration" | "enum_declaration" => {
                header(word("declared_name"), self.php_bases(&parts), self.php_block(&parts, "class_body", depth).unwrap_or_default())
            }
            "enum_case" => return item(word("case_name").unwrap_or_default(), self.php_last(&parts, depth), line),
            "block" | "colon_block" => Node::Body(self.php_items(&parts, depth)),
            "if_statement" => self.php_branches(&parts, depth),
            "while_statement" => Node::While(Box::new(self.php_test(&parts, depth)), Box::new(self.php_body(&parts, depth))),
            "do_statement" => {
                let test = self.php_find(&parts, "head").map(|_| self.php_test(&parts, depth));
                Expr::repeated(self.php_body(&parts, depth), test, line)
            }
            "for_statement" => Expr::counted(self.php_head(&parts, depth), self.php_body(&parts, depth), line),
            "foreach_statement" => {
                let mut head = self.php_head(&parts, depth).into_iter();
                let list = head.next().unwrap_or_default();
                walked(list, head.flatten().collect(), self.php_body(&parts, depth), line)
            }
            "switch_statement" => Expr::switched(self.php_test(&parts, depth), self.php_braced(&parts, depth), line, end),
            "case_label" | "default_label" => Node::Case(items()),
            "try_statement" => self.php_attempt(&parts, depth),
            "return_statement" => Node::Return(self.php_last(&parts, depth).map(Box::new)),
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `{ a, b => c, default => d }`
    fn php_arms(&self, parts: &[u32], depth: u32) -> Vec<Arm> {
        let arms = self.php_find(parts, "arms").map_or_else(Vec::new, |arms| self.children(arms));
        let read = |arm: u32| {
            let parts = self.children(arm);
            let arrow = parts.iter().position(|part| self.kind(*part) == "=>")?;
            let value = self.php_last(&parts[arrow..], depth).unwrap_or_else(|| Expr::nothing(self.end_line(arm), self.end_line(arm)));
            Some(Arm { tests: self.php_plain(&parts[..arrow], depth), value })
        };
        arms.into_iter().filter(|arm| self.kind(*arm) == "match_arm").filter_map(read).collect()
    }

    /// What `new` makes.
    fn php_instance(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        if let Some(class) = self.php_find(parts, "anonymous_class") {
            let parts = self.children(class);
            let args = self.php_inside(&parts, "call_arguments", depth).unwrap_or_default();
            let body = self.php_block(&parts, "class_body", depth).unwrap_or_default();
            return Expr::new(Expr::nested(args, self.php_bases(&parts), body, line, end), line, end);
        }
        let made_of = |part: &u32| matches!(self.kind(*part), "name" | "variable_name" | "parenthesized_expression");
        let Some(at) = parts.iter().position(made_of) else { return Expr::nothing(line, line) };
        let mut of = self.php_nested(parts[at], depth);
        let (mut op, mut args) = (None, Vec::new());
        for part in parts[at + 1..].iter().copied() {
            let items = || self.php_items(&self.children(part), depth);
            match self.kind(part) {
                "->" => op = Some(self.text(part)),
                "index_arguments" => {
                    let from = of.line;
                    of = Expr::new(Node::Index(Box::new(of), items()), from, self.end_line(part));
                }
                "call_arguments" => args = self.php_inside(&[part], "call_arguments", depth).unwrap_or_default(),
                _ => {
                    if let (Some(op), Some(key)) = (op.take(), self.php_key(part, depth)) {
                        of = member(of, op, key, self.end_line(part));
                    }
                }
            }
        }
        made(callee(of, self.kind(parts[at]) == "variable_name"), args, line, end)
    }

    /// The code in a string.
    fn php_pieces(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let mut found = Vec::new();
        for part in parts.iter().copied() {
            let (line, end) = (self.line(part), self.end_line(part));
            match self.kind(part) {
                "reference" => found.push(reference(self.text(part), line)),
                "interpolation" => found.push(Expr::list(self.php_plain(&self.children(part), depth), false, line, end)),
                _ => {}
            }
        }
        found
    }

    fn php_attempt(&self, parts: &[u32], depth: u32) -> Node {
        let mut found = Try { body: self.php_braced(parts, depth), handlers: Vec::new(), last: None };
        for part in parts.iter().copied() {
            match self.kind(part) {
                "catch_clause" => {
                    let inner = self.children(part);
                    let head = self.php_inside(&inner, "head", depth).unwrap_or_default();
                    found.handlers.push(handler(head, self.php_braced(&inner, depth)));
                }
                "finally_clause" => {
                    let inner = self.children(part);
                    found.last = Some(self.php_braced(&inner, depth));
                }
                _ => {}
            }
        }
        Node::Try(Box::new(found))
    }
}
