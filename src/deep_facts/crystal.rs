//! Crystal and Ruby off the CST: the tree `src/parser/crystal.rs` builds from
//! tokens. The grammars of both languages name their shapes alike.
//!
//! What the tree means is in `src/parser/crystal_record.rs`, for both readers.

use super::*;
use crate::parser::crystal_record::Writer;
use crate::parser::crystal_tree::{field, hole, label, omitted, symbol, type_name, unquoted, Control, Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_crystal(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let program = self.crystal_body_of(self.stack[0].node, 0, 1, line, 0);
            if self.is_ruby() {
                Writer::ruby(self, &program);
            } else {
                Writer::crystal(self, &program);
            }
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    #[inline]
    fn is_ruby(&self) -> bool {
        self.language.name == "ruby"
    }

    #[inline]
    fn crystal_child_at(&self, id: u32, index: usize) -> Option<u32> {
        let mut child = self.node(id).first_child;
        let mut i = 0;
        while child != NONE {
            if i == index {
                return Some(child);
            }
            child = self.node(child).next_sibling;
            i += 1;
        }
        None
    }

    #[inline]
    fn crystal_last_child(&self, id: u32) -> Option<u32> {
        let mut child = self.node(id).first_child;
        let mut last = NONE;
        while child != NONE {
            last = child;
            child = self.node(child).next_sibling;
        }
        (last != NONE).then_some(last)
    }

    #[inline]
    fn crystal_is_chain_kind(kind: &str) -> bool {
        matches!(
            kind,
            "modified"
                | "assignment"
                | "sequence"
                | "do_call"
                | "named_argument"
                | "key_value"
                | "declaration"
                | "proc_type"
                | "conditional"
                | "binary"
                | "typed_literal"
                | "marked"
                | "member"
                | "call"
                | "element_reference"
                | "command_call"
                | "call_with_block"
                | "joined"
                | "tagged"
        )
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn crystal_expression(&self, id: u32, depth: u32) -> Expr {
        if !Self::crystal_is_chain_kind(self.kind(id)) {
            return self.crystal_operand(id, depth);
        }
        let first = self.node(id).first_child;
        if first == NONE {
            return self.crystal_operand(id, depth);
        }
        if !Self::crystal_is_chain_kind(self.kind(first)) {
            let left = self.crystal_operand(first, depth);
            return self.crystal_step(left, id, depth);
        }
        let mut chain = Vec::with_capacity(4);
        chain.push(id);
        let mut at = first;
        while Self::crystal_is_chain_kind(self.kind(at)) {
            let next = self.node(at).first_child;
            if next == NONE {
                break;
            }
            chain.push(at);
            at = next;
        }
        let mut left = self.crystal_operand(at, depth);
        for at in chain.into_iter().rev() {
            left = self.crystal_step(left, at, depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn crystal_step(&self, left: Expr, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        let second = if first != NONE { self.node(first).next_sibling } else { NONE };
        if second == NONE {
            return left;
        }
        let mut last = second;
        let mut has_more = false;
        let mut cur = self.node(second).next_sibling;
        while cur != NONE {
            has_more = true;
            last = cur;
            cur = self.node(cur).next_sibling;
        }
        let (line, end) = (left.line, self.end_line(id));
        let node = match self.kind(id) {
            "modified" => {
                let inner = self.children(last);
                if inner.len() > 1 {
                    return Expr::modified(left, self.text(inner[0]), self.crystal_condition(&inner[1..], depth));
                }
                return left;
            }
            "assignment" | "key_value" | "proc_type" | "binary" if has_more => {
                return Expr::infix(self.text(second), left, self.crystal_nested(last, depth));
            }
            "sequence" if has_more => return Expr::comma(left, self.crystal_nested(last, depth)),
            "named_argument" if has_more => return Expr::named(left, self.crystal_nested(last, depth)),
            "member" if self.is_ruby() && self.kind(last) == "parenthesized_expression" => {
                let at = self.line(last);
                let name = Expr::new(Node::Name("call".to_string()), at, at);
                return Expr::call(Expr::member(left, name, false), self.crystal_children_items(last, 0, depth), end);
            }
            "member" if has_more => {
                return Expr::member(left, self.crystal_field(last, depth), self.text(second) == b"::");
            }
            "declaration" => {
                let rhs = self.crystal_nested(last, depth);
                let typed = Expr::new(Node::Typed(Box::new(left), type_name(&rhs)), line, end);
                return match rhs.node {
                    Node::Block(_, params, body) => Expr::block(typed, params, *body, end),
                    _ => typed,
                };
            }
            "conditional" => {
                let inner = self.children(last);
                let other = inner.iter().position(|part| self.kind(*part) == "ternary_colon").unwrap_or(inner.len());
                let mut sides = vec![left];
                for arm in [inner.get(1..other), inner.get(other + 1..)] {
                    sides.extend(arm.filter(|arm| !arm.is_empty()).map(|arm| self.crystal_value(arm, depth)));
                }
                Node::Merge(sides)
            }
            "call" => {
                return Expr::call(left, self.crystal_children_items(last, 0, depth), end);
            }
            "command_call" => {
                return Expr::call(left, self.crystal_parameters_of(last, 1, depth), end);
            }
            "element_reference" => Node::Index(Box::new(left), self.crystal_children_items(last, 0, depth)),
            "do_call" | "call_with_block" => {
                let mut params = Vec::new();
                let mut child = self.node(last).first_child;
                while child != NONE {
                    if self.kind(child) == "block_parameters" {
                        params = self.crystal_children_items(child, 0, depth);
                        break;
                    }
                    child = self.node(child).next_sibling;
                }
                return Expr::block(left, params, self.crystal_attempt_of(last, 0, line, end, depth), end);
            }
            "joined" if self.kind(last) == "glued_expression" => {
                let items = self.crystal_children_items(last, 0, depth);
                return Expr::glued(left, &hole(&items), items, end);
            }
            "joined" | "typed_literal" if matches!(self.kind(last), "interpolated_string" | "heredoc_body" | "tuple") => {
                let mut items = vec![left];
                self.crystal_push_children_items(last, 0, depth, &mut items);
                Node::Merge(items)
            }
            _ => return left,
        };
        Expr::new(node, line, end)
    }

    #[inline]
    fn crystal_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            let line = self.line(id);
            return Expr::nothing(line, self.end_line(id));
        }
        self.crystal_expression(id, depth + 1)
    }

    /// `x`, or `x = y = z`, flat among the children of what holds it.
    fn crystal_value(&self, parts: &[u32], depth: u32) -> Expr {
        let len = parts.len();
        if len == 0 {
            return self.crystal_nested(0, depth);
        }
        if len <= 2 {
            return self.crystal_nested(parts[0], depth);
        }
        let mut idx = (len - 1) & !1;
        let mut value = self.crystal_nested(parts[idx], depth);
        while idx >= 2 {
            idx -= 2;
            value = Expr::infix(self.text(parts[idx + 1]), self.crystal_nested(parts[idx], depth), value);
        }
        value
    }

    /// `a, b = c`, flat among the children of what hands them on.
    fn crystal_parameters(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let args = parts.split(|part| matches!(self.kind(*part), "," | "bare_comma"));
        args.filter(|arg| !arg.is_empty()).map(|arg| self.crystal_value(arg, depth)).collect()
    }

    fn crystal_parameters_of(&self, parent: u32, skip: usize, depth: u32) -> Vec<Expr> {
        let mut out = Vec::new();
        let mut seg = Vec::new();
        let mut child = self.node(parent).first_child;
        let mut skipped = 0;
        while child != NONE {
            if skipped < skip {
                skipped += 1;
                child = self.node(child).next_sibling;
                continue;
            }
            if matches!(self.kind(child), "," | "bare_comma") {
                if !seg.is_empty() {
                    out.push(self.crystal_value(&seg, depth));
                    seg.clear();
                }
            } else {
                seg.push(child);
            }
            child = self.node(child).next_sibling;
        }
        if !seg.is_empty() {
            out.push(self.crystal_value(&seg, depth));
        }
        out
    }

    /// `a and b`, flat among the children of a clause.
    fn crystal_condition(&self, parts: &[u32], depth: u32) -> Expr {
        let mut sides = parts.split(|part| self.kind(*part) == "word_operator").filter(|side| !side.is_empty());
        let mut words = parts.iter().filter(|part| self.kind(**part) == "word_operator");
        let first = sides.next().map_or_else(|| Expr::nothing(1, 1), |side| self.crystal_value(side, depth));
        sides.fold(first, |left, side| {
            Expr::infix(words.next().map_or(b"", |word| self.text(*word)), left, self.crystal_value(side, depth))
        })
    }

    #[inline]
    fn crystal_push_item(&self, part: u32, depth: u32, items: &mut Vec<Expr>) {
        match self.kind(part) {
            "newline" | ";" | "," | "bare_comma" | "then" | "end" | "annotation_use" | "block_parameters" => {}
            // `class A ... end if b`
            "modifier_clause" => {
                let inner = self.children(part);
                if let Some(before) = items.pop().filter(|_| inner.len() > 1) {
                    let test = self.crystal_condition(&inner[1..], depth);
                    items.push(Expr::modified(before, self.text(inner[0]), test));
                }
            }
            "rescue_clause" | "elsif_clause" | "else_clause" | "ensure_clause" | "when_clause" | "chosen_tag" => {}
            "string_field" | "interpolation" => self.crystal_push_children_items(part, 0, depth, items),
            "macro_tag" | "choice_tag" => items.push(self.crystal_tag(part, depth)),
            "expression_statement" => {
                let first = self.node(part).first_child;
                if first != NONE {
                    items.push(self.crystal_nested(first, depth));
                }
            }
            _ if self.crystal_is_token(part) => {}
            _ => items.push(self.crystal_nested(part, depth)),
        }
    }

    fn crystal_push_children_items(&self, parent: u32, skip: usize, depth: u32, items: &mut Vec<Expr>) {
        let mut child = self.node(parent).first_child;
        let mut skipped = 0;
        while child != NONE && skipped < skip {
            child = self.node(child).next_sibling;
            skipped += 1;
        }
        while child != NONE {
            self.crystal_push_item(child, depth, items);
            child = self.node(child).next_sibling;
        }
    }

    fn crystal_children_items(&self, parent: u32, skip: usize, depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        self.crystal_push_children_items(parent, skip, depth, &mut items);
        items
    }

    /// Items for an array, tuple, or hash literal, dropping pure `Node::Constant`
    /// elements so large constant data tables allocate no `Vec<Expr>`.
    fn crystal_merge_children(&self, parent: u32, depth: u32) -> Node {
        let mut items = Vec::new();
        let mut child = self.node(parent).first_child;
        while child != NONE {
            let next = self.node(child).next_sibling;
            let followed_by_modifier = next != NONE && self.kind(next) == "modifier_clause";
            if !followed_by_modifier {
                let mut target = child;
                if self.kind(target) == "expression_statement" {
                    let first = self.node(target).first_child;
                    if first == NONE {
                        child = next;
                        continue;
                    }
                    target = first;
                }
                if matches!(self.kind(target), "number" | "constant" | "regex") {
                    child = next;
                    continue;
                }
            }
            let before_len = items.len();
            self.crystal_push_item(child, depth, &mut items);
            if !followed_by_modifier && items.len() == before_len + 1 && matches!(items[before_len].node, Node::Constant) {
                items.pop();
            }
            child = next;
        }
        if items.is_empty() {
            Node::Constant
        } else {
            Node::Merge(items)
        }
    }

    /// The statements or the items among `parts`; what only separates or
    /// encloses them is left out.
    fn crystal_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        for part in parts.iter().copied() {
            self.crystal_push_item(part, depth, &mut items);
        }
        items
    }

    /// True for a bracket, a keyword and the text of a string.
    #[inline]
    fn crystal_is_token(&self, id: u32) -> bool {
        self.node(id).first_child == NONE
            && !matches!(
                self.kind(id),
                "identifier"
                    | "constant"
                    | "number"
                    | "instance_variable"
                    | "class_variable"
                    | "symbol"
                    | "string"
                    | "omitted_label"
                    | "regex"
                    | "return_statement"
                    | "break_statement"
                    | "next_statement"
            )
    }

    fn crystal_body_of(&self, parent: u32, skip: usize, line: u32, end: u32, depth: u32) -> Expr {
        Expr::new(Node::Body(self.crystal_children_items(parent, skip, depth)), line, end)
    }

    /// Statements, and what happens when one of them raises.
    fn crystal_attempt_of(&self, parent: u32, skip: usize, line: u32, end: u32, depth: u32) -> Expr {
        let body = self.crystal_body_of(parent, skip, line, end, depth);
        let mut handlers = Vec::new();
        let mut other = None;
        let mut last = None;
        let mut part = self.node(parent).first_child;
        let mut skipped = 0;
        while part != NONE && skipped < skip {
            part = self.node(part).next_sibling;
            skipped += 1;
        }
        while part != NONE {
            match self.kind(part) {
                "rescue_clause" => {
                    let (at, to) = (self.line(part), self.end_line(part));
                    let first = self.node(part).first_child;
                    let second = if first != NONE { self.node(first).next_sibling } else { NONE };
                    let of = (second != NONE && self.kind(second) == "expression_statement").then_some(second);
                    let name = of.and_then(|of| {
                        let inner_first = self.node(of).first_child;
                        (inner_first != NONE).then(|| self.crystal_nested(inner_first, depth)).and_then(|e| e.rescued())
                    });
                    handlers.push((name, self.crystal_body_of(part, 1 + usize::from(of.is_some()), at, to, depth)));
                }
                "else_clause" => {
                    let (at, to) = (self.line(part), self.end_line(part));
                    other = Some(self.crystal_body_of(part, 0, at, to, depth));
                }
                "ensure_clause" => {
                    let (at, to) = (self.line(part), self.end_line(part));
                    last = Some(self.crystal_body_of(part, 0, at, to, depth));
                }
                _ => {}
            }
            part = self.node(part).next_sibling;
        }
        if handlers.is_empty() && other.is_none() && last.is_none() {
            return body;
        }
        Expr::new(Node::Try(Box::new(Try { body, handlers, other, last })), line, end)
    }

    /// `{% if a %}`: what it does, and the code in it.
    fn crystal_tag(&self, id: u32, depth: u32) -> Expr {
        let parts = self.children(id);
        let control = parts.get(1).filter(|word| self.kind(**word) == "macro_control");
        let word = control.map_or(&b""[..], |word| self.text(*word));
        // `for a, b in c` names what it runs over last.
        let from = parts.iter().rposition(|part| self.kind(*part) == "in").map_or(0, |at| at + 1);
        let items = self.crystal_items(&parts[from..], depth);
        Expr::new(Node::Tag(Control::of(word), items), self.line(id), self.end_line(id))
    }

    fn crystal_field(&self, id: u32, depth: u32) -> Expr {
        match self.kind(id) {
            "index_arguments" => {
                Expr::new(Node::Merge(self.crystal_children_items(id, 0, depth)), self.line(id), self.end_line(id))
            }
            _ => self.crystal_nested(id, depth),
        }
    }

    fn crystal_operand(&self, id: u32, depth: u32) -> Expr {
        let kind = self.kind(id);
        // Fast paths for single-line leaf tokens: no children walk and one line lookup.
        match kind {
            "identifier" => {
                let line = self.line(id);
                return Expr::new(Node::Name(String::from_utf8_lossy(self.text(id)).into_owned()), line, line);
            }
            "instance_variable" | "class_variable" => {
                let line = self.line(id);
                return Expr::new(field(self.text(id)), line, line);
            }
            "number" | "constant" => {
                let line = self.line(id);
                return Expr::nothing(line, line);
            }
            "omitted_label" => {
                let line = self.line(id);
                return Expr::new(omitted(self.text(id), line), line, line);
            }
            "string" => {
                return Expr::new(unquoted(self.text(id)), self.line(id), self.end_line(id));
            }
            "symbol" => {
                let line = self.line(id);
                let end = self.end_line(id);
                return Expr::new(symbol(self.text(id)), line, end);
            }
            "regex" => {
                return Expr::nothing(self.line(id), self.end_line(id));
            }
            _ => {}
        }

        let (line, end) = (self.line(id), self.end_line(id));
        let second = || {
            self.crystal_child_at(id, 1)
                .map_or_else(|| Expr::nothing(line, line), |part| self.crystal_nested(part, depth))
        };
        let node = match kind {
            "not_expression" => {
                let parts = self.children(id);
                Node::Merge(vec![self.crystal_value(parts.get(1..).unwrap_or_default(), depth)])
            }
            "label_argument" => {
                let first = self.node(id).first_child;
                Node::Label(label(self.text(first)), Box::new(second()))
            }
            // `f(out x)` stores into `x`.
            "unary" if self.text(self.node(id).first_child) == b"out" => {
                Node::Assign(Box::new(second()), Box::new(Expr::nothing(line, line)), false)
            }
            "unary" => Expr::prefixed(self.text(self.node(id).first_child), second()),
            "parenthesized_expression" => return Expr::group(self.crystal_children_items(id, 0, depth), line, end),
            "leaded_value" => {
                let first = self.node(id).first_child;
                let mut items = self.crystal_children_items(first, 0, depth);
                items.push(second());
                Node::Merge(items)
            }
            "array" | "tuple" | "hash" => self.crystal_merge_children(id, depth),
            "interpolated_string" | "heredoc_body" => Node::Merge(self.crystal_children_items(id, 0, depth)),
            "macro_choice" => Node::Choice(self.crystal_children_items(id, 0, depth)),
            "tagged_value" => return second(),
            "macro_expression" => {
                let items = self.crystal_children_items(id, 0, depth);
                Node::Written(hole(&items), items)
            }
            "written_name" => return self.crystal_written_of(id, depth),
            "implicit_call" => {
                let field = self
                    .crystal_child_at(id, 1)
                    .map_or_else(|| Expr::nothing(line, line), |part| self.crystal_field(part, depth));
                return Expr::member(Expr::nothing(line, line), field, false);
            }
            "global_name" => return second(),
            "proc_literal" => {
                let params = self.crystal_child_at(id, 1).map_or_else(Vec::new, |given| match self.kind(given) {
                    "parenthesized_expression" => self.crystal_children_items(given, 0, depth),
                    "proc_parameters" => {
                        let first = self.node(given).first_child;
                        if first != NONE && self.node(first).next_sibling == NONE && self.kind(first) == "parenthesized_expression" {
                            self.crystal_children_items(first, 0, depth)
                        } else {
                            let inner = self.children(given);
                            self.crystal_parameters(&inner, depth)
                        }
                    }
                    _ => Vec::new(),
                });
                let body = self
                    .crystal_last_child(id)
                    .map_or_else(|| Expr::new(Node::Body(Vec::new()), line, end), |body| self.crystal_attempt_of(body, 0, line, end, depth));
                Node::Proc(params, Box::new(body))
            }
            "return_statement" => Node::Return(self.crystal_child_at(id, 1).map(|part| Box::new(self.crystal_nested(part, depth)))),
            "break_statement" | "next_statement" => match self.crystal_child_at(id, 1) {
                Some(part) => Node::Merge(vec![self.crystal_nested(part, depth)]),
                None => Node::Constant,
            },
            "with_expression" => Node::Merge(self.crystal_children_items(id, 0, depth)),
            "if_statement" | "unless_statement" => {
                let mut arms = vec![(Some(second()), self.crystal_body_of(id, 2, line, end, depth))];
                self.crystal_arms_of(id, &mut arms, depth);
                Node::Branch(arms)
            }
            "while_statement" | "until_statement" => {
                Node::While(Box::new(second()), Box::new(self.crystal_body_of(id, 2, line, end, depth)))
            }
            "case_statement" | "select_statement" => {
                let mut arms = Vec::new();
                self.crystal_arms_of(id, &mut arms, depth);
                let mut items = self.crystal_children_items(id, 0, depth);
                items.push(Expr::new(Node::Branch(arms), line, end));
                Node::Body(items)
            }
            "for_statement" => {
                let list = self
                    .crystal_child_at(id, 3)
                    .map_or_else(|| Expr::nothing(line, line), |list| self.crystal_nested(list, depth));
                Expr::walked(second(), list, self.crystal_body_of(id, 4, line, end, depth))
            }
            "begin_statement" => return self.crystal_attempt_of(id, 1, line, end, depth),
            "require_statement" => match second().node {
                Node::Text(module) => Node::Require(module),
                _ => Node::Constant,
            },
            "module_definition" | "class_definition" | "struct_definition" | "union_definition" | "enum_definition"
            | "lib_definition" | "annotation_definition" => {
                Expr::opened(second(), self.crystal_attempt_of(id, 2, line, end, depth))
            }
            "alias_declaration" if self.is_ruby() => {
                let of = self
                    .crystal_child_at(id, 2)
                    .map_or_else(|| Expr::nothing(line, line), |of| self.crystal_nested(of, depth));
                Expr::alias(second(), of)
            }
            "alias_declaration" | "type_declaration" | "visible_definition" => return second(),
            "method_declaration" => {
                if self.crystal_child_at(id, 3).is_some() {
                    let parts = self.children(id);
                    Node::Method(Box::new(second()), Box::new(self.crystal_value(&parts[3..], depth)))
                } else {
                    Node::Method(Box::new(second()), Box::new(Expr::nothing(line, line)))
                }
            }
            "fun_declaration" => Node::Method(Box::new(second()), Box::new(Expr::nothing(line, line))),
            "method_definition" | "fun_definition" | "macro_definition" => {
                let skip = if self.crystal_child_at(id, 2).is_some_and(|part| self.kind(part) == "bounds") { 3 } else { 2 };
                let body = Box::new(self.crystal_attempt_of(id, skip, line, end, depth));
                if kind == "macro_definition" {
                    Node::Macro(Box::new(second()), body)
                } else {
                    Node::Method(Box::new(second()), body)
                }
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// A name that a macro writes: `get_{{name}}_id`.
    fn crystal_written_of(&self, id: u32, depth: u32) -> Expr {
        let first = self.node(id).first_child;
        if first == NONE {
            return Expr::nothing(1, 1);
        }
        let mut name = match self.kind(first) {
            "name_stem" => {
                let text = String::from_utf8_lossy(self.text(first)).into_owned();
                let line = self.line(first);
                Expr::new(Node::Written(text, Vec::new()), line, line)
            }
            _ => self.crystal_nested(first, depth),
        };
        let mut part = self.node(first).next_sibling;
        while part != NONE {
            name = if self.kind(part) == "glued_expression" {
                let items = self.crystal_children_items(part, 0, depth);
                Expr::glued(name, &hole(&items), items, self.end_line(part))
            } else {
                Expr::glued(name, &String::from_utf8_lossy(self.text(part)), Vec::new(), self.end_line(part))
            };
            part = self.node(part).next_sibling;
        }
        name
    }

    fn crystal_arms_of(&self, parent: u32, arms: &mut Vec<(Option<Expr>, Expr)>, depth: u32) {
        let mut part = self.node(parent).first_child;
        while part != NONE {
            match self.kind(part) {
                "elsif_clause" | "when_clause" => {
                    let first = self.node(part).first_child;
                    let second = if first != NONE { self.node(first).next_sibling } else { NONE };
                    if second != NONE {
                        let (line, end) = (self.line(part), self.end_line(part));
                        let test = self.crystal_nested(second, depth);
                        let test = if self.is_ruby() && self.kind(first) == "in" { test.pattern() } else { test };
                        arms.push((Some(test), self.crystal_body_of(part, 2, line, end, depth)));
                    }
                }
                "else_clause" => {
                    let (line, end) = (self.line(part), self.end_line(part));
                    arms.push((None, self.crystal_body_of(part, 0, line, end, depth)));
                }
                _ => {}
            }
            part = self.node(part).next_sibling;
        }
    }
}
