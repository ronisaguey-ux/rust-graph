//! Crystal and Ruby off the CST: the tree `src/parser/crystal.rs` builds from
//! tokens. The grammars of both languages name their shapes alike.
//!
//! What the tree means is in `src/parser/crystal_record.rs`, for both readers.

use super::*;
use crate::parser::crystal_record::Writer;
use crate::parser::crystal_tree::{field, hole, label, omitted, symbol, unquoted, Control, Expr, Node, Try};
use crate::parser::fortran::MAX_DEPTH;

impl Walker<'_> {
    pub(crate) fn run_crystal(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let program = self.crystal_body(&self.children(self.stack[0].node), 1, line, 0);
            if self.is_ruby() {
                Writer::ruby(self, &program);
            } else {
                Writer::new(self).statement(&program);
            }
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn is_ruby(&self) -> bool {
        self.language.name == "ruby"
    }

    /// The operator chain that starts at `id` is walked and not recursed into:
    /// a sum may have any length.
    fn crystal_expression(&self, id: u32, depth: u32) -> Expr {
        let mut chain = Vec::new();
        let mut at = id;
        while matches!(
            self.kind(at),
            "modified" | "assignment" | "sequence" | "do_call" | "named_argument" | "key_value" | "declaration"
                | "proc_type" | "conditional" | "binary" | "typed_literal" | "marked" | "member" | "call"
                | "element_reference" | "command_call" | "call_with_block" | "joined" | "tagged"
        ) {
            let children = self.children(at);
            let Some(first) = children.first().copied() else { break };
            chain.push((at, children));
            at = first;
        }
        let mut left = self.crystal_operand(at, depth);
        for (at, children) in chain.into_iter().rev() {
            left = self.crystal_step(left, at, &children[1..], depth);
        }
        left
    }

    /// `left` and what an operator or a bracket after it adds.
    fn crystal_step(&self, left: Expr, id: u32, rest: &[u32], depth: u32) -> Expr {
        let (line, end) = (left.line, self.end_line(id));
        let Some(last) = rest.last().copied() else { return left };
        let node = match self.kind(id) {
            "modified" => {
                let inner = self.children(last);
                if inner.len() > 1 {
                    return Expr::modified(left, self.text(inner[0]), self.crystal_condition(&inner[1..], depth));
                }
                return left;
            }
            "assignment" | "key_value" | "proc_type" | "binary" if rest.len() > 1 => {
                return Expr::infix(self.text(rest[0]), left, self.crystal_nested(last, depth));
            }
            "sequence" if rest.len() > 1 => return Expr::comma(left, self.crystal_nested(last, depth)),
            "named_argument" if rest.len() > 1 => return Expr::named(left, self.crystal_nested(last, depth)),
            "member" if self.is_ruby() && self.kind(last) == "parenthesized_expression" => {
                let inner = self.children(last);
                let name = Expr::new(Node::Name("call".to_string()), self.line(last), self.line(last));
                return Expr::call(Expr::member(left, name, false), self.crystal_items(&inner, depth), end);
            }
            "member" if rest.len() > 1 => {
                return Expr::member(left, self.crystal_field(last, depth), self.text(rest[0]) == b"::");
            }
            "declaration" => Node::Typed(Box::new(left)),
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
                let inner = self.children(last);
                return Expr::call(left, self.crystal_items(&inner, depth), end);
            }
            "command_call" => {
                let inner = self.children(last);
                return Expr::call(left, self.crystal_parameters(&inner[1..], depth), end);
            }
            "element_reference" => {
                let inner = self.children(last);
                Node::Index(Box::new(left), self.crystal_items(&inner, depth))
            }
            "do_call" | "call_with_block" => {
                let inner = self.children(last);
                let given = inner.iter().find(|part| self.kind(**part) == "block_parameters");
                let params = given.map_or_else(Vec::new, |given| self.crystal_items(&self.children(*given), depth));
                return Expr::block(left, params, self.crystal_attempt(&inner, line, end, depth), end);
            }
            "joined" if self.kind(last) == "glued_expression" => {
                let inner = self.children(last);
                let items = self.crystal_items(&inner, depth);
                return Expr::glued(left, &hole(&items), items, end);
            }
            "joined" | "typed_literal" if matches!(self.kind(last), "interpolated_string" | "heredoc_body" | "tuple") => {
                let inner = self.children(last);
                let mut items = vec![left];
                items.append(&mut self.crystal_items(&inner, depth));
                Node::Merge(items)
            }
            _ => return left,
        };
        Expr::new(node, line, end)
    }

    fn crystal_nested(&self, id: u32, depth: u32) -> Expr {
        if depth >= MAX_DEPTH {
            return Expr::nothing(self.line(id), self.end_line(id));
        }
        self.crystal_expression(id, depth + 1)
    }

    /// `x`, or `x = y = z`, flat among the children of what holds it.
    fn crystal_value(&self, parts: &[u32], depth: u32) -> Expr {
        let sides: Vec<&[u32]> = parts.chunks(2).collect();
        let mut sides = sides.into_iter().rev();
        let last = sides.next().map_or(0, |side| side[0]);
        sides.fold(self.crystal_nested(last, depth), |value, side| {
            Expr::infix(self.text(side[1]), self.crystal_nested(side[0], depth), value)
        })
    }

    /// `a, b = c`, flat among the children of what hands them on.
    fn crystal_parameters(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let args = parts.split(|part| matches!(self.kind(*part), "," | "bare_comma"));
        args.filter(|arg| !arg.is_empty()).map(|arg| self.crystal_value(arg, depth)).collect()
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

    /// The statements or the items among `parts`; what only separates or
    /// encloses them is left out.
    fn crystal_items(&self, parts: &[u32], depth: u32) -> Vec<Expr> {
        let mut items = Vec::new();
        for part in parts.iter().copied() {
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
                "string_field" | "interpolation" => items.append(&mut self.crystal_items(&self.children(part), depth)),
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
        items
    }

    /// True for a bracket, a keyword and the text of a string.
    fn crystal_is_token(&self, id: u32) -> bool {
        self.node(id).first_child == NONE
            && !matches!(
                self.kind(id),
                "identifier" | "constant" | "number" | "instance_variable" | "class_variable" | "symbol" | "string"
                    | "omitted_label"
                    | "regex" | "return_statement" | "break_statement" | "next_statement"
            )
    }

    fn crystal_body(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        Expr::new(Node::Body(self.crystal_items(parts, depth)), line, end)
    }

    /// Statements, and what happens when one of them raises.
    fn crystal_attempt(&self, parts: &[u32], line: u32, end: u32, depth: u32) -> Expr {
        let body = self.crystal_body(parts, line, end, depth);
        let mut found = Try { body, handlers: Vec::new(), other: None, last: None };
        for part in parts.iter().copied() {
            let inner = self.children(part);
            let (at, to) = (self.line(part), self.end_line(part));
            match self.kind(part) {
                "rescue_clause" => {
                    let of = inner.get(1).filter(|of| self.kind(**of) == "expression_statement").copied();
                    let name = of.and_then(|of| self.crystal_items(&[of], depth).first()?.rescued());
                    let rest = &inner[1 + usize::from(of.is_some())..];
                    found.handlers.push((name, self.crystal_body(rest, at, to, depth)));
                }
                "else_clause" => found.other = Some(self.crystal_body(&inner, at, to, depth)),
                "ensure_clause" => found.last = Some(self.crystal_body(&inner, at, to, depth)),
                _ => {}
            }
        }
        if found.handlers.is_empty() && found.other.is_none() && found.last.is_none() {
            return found.body;
        }
        Expr::new(Node::Try(Box::new(found)), line, end)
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
                Expr::new(Node::Merge(self.crystal_items(&self.children(id), depth)), self.line(id), self.end_line(id))
            }
            _ => self.crystal_nested(id, depth),
        }
    }

    fn crystal_operand(&self, id: u32, depth: u32) -> Expr {
        let (line, end) = (self.line(id), self.end_line(id));
        let (kind, parts) = (self.kind(id), self.children(id));
        let text = || String::from_utf8_lossy(self.text(id)).into_owned();
        let second = || parts.get(1).map_or_else(|| Expr::nothing(line, line), |part| self.crystal_nested(*part, depth));
        let rest = |from: usize| parts.get(from..).unwrap_or_default();
        let node = match kind {
            "identifier" => Node::Name(text()),
            "instance_variable" | "class_variable" => field(self.text(id)),
            "string" => unquoted(self.text(id)),
            "symbol" if self.is_ruby() => symbol(self.text(id)),
            "omitted_label" => omitted(self.text(id), line),
            "not_expression" => Node::Merge(vec![self.crystal_value(rest(1), depth)]),
            "label_argument" => Node::Label(label(self.text(parts[0])), Box::new(second())),
            // `f(out x)` stores into `x`.
            "unary" if self.text(parts[0]) == b"out" => {
                Node::Assign(Box::new(second()), Box::new(Expr::nothing(line, line)), false)
            }
            "unary" => Expr::prefixed(self.text(parts[0]), second()),
            "parenthesized_expression" => return Expr::group(self.crystal_items(&parts, depth), line, end),
            "leaded_value" => {
                let mut items = self.crystal_items(&self.children(parts[0]), depth);
                items.push(second());
                Node::Merge(items)
            }
            "array" | "tuple" | "hash" | "interpolated_string" | "heredoc_body" => Node::Merge(self.crystal_items(&parts, depth)),
            "macro_choice" => Node::Choice(self.crystal_items(&parts, depth)),
            "tagged_value" => return second(),
            "macro_expression" => {
                let items = self.crystal_items(&parts, depth);
                Node::Written(hole(&items), items)
            }
            "written_name" => return self.crystal_written(&parts, depth),
            "implicit_call" => {
                let field = parts.get(1).map_or_else(|| Expr::nothing(line, line), |part| self.crystal_field(*part, depth));
                return Expr::member(Expr::nothing(line, line), field, false);
            }
            "global_name" => return second(),
            "proc_literal" => {
                let params = parts.get(1).map_or_else(Vec::new, |given| match self.kind(*given) {
                    "parenthesized_expression" => self.crystal_items(&self.children(*given), depth),
                    "proc_parameters" => match self.children(*given)[..] {
                        [group] if self.kind(group) == "parenthesized_expression" => self.crystal_items(&self.children(group), depth),
                        ref given => self.crystal_parameters(given, depth),
                    },
                    _ => Vec::new(),
                });
                let body = parts.last().map_or_else(Vec::new, |body| self.children(*body));
                Node::Proc(params, Box::new(self.crystal_attempt(&body, line, end, depth)))
            }
            "return_statement" => Node::Return((parts.len() > 1).then(|| Box::new(second()))),
            "break_statement" | "next_statement" if parts.len() > 1 => Node::Merge(vec![second()]),
            "with_expression" => Node::Merge(self.crystal_items(&parts, depth)),
            "if_statement" | "unless_statement" => {
                let mut arms = vec![(Some(second()), self.crystal_body(rest(2), line, end, depth))];
                self.crystal_arms(&parts, &mut arms, depth);
                Node::Branch(arms)
            }
            "while_statement" | "until_statement" => {
                Node::While(Box::new(second()), Box::new(self.crystal_body(rest(2), line, end, depth)))
            }
            "case_statement" | "select_statement" => {
                let mut arms = Vec::new();
                self.crystal_arms(&parts, &mut arms, depth);
                let mut items = self.crystal_items(&parts, depth);
                items.push(Expr::new(Node::Branch(arms), line, end));
                Node::Body(items)
            }
            "for_statement" => {
                let list = parts.get(3).map_or_else(|| Expr::nothing(line, line), |list| self.crystal_nested(*list, depth));
                Expr::walked(second(), list, self.crystal_body(rest(4), line, end, depth))
            }
            "begin_statement" => return self.crystal_attempt(rest(1), line, end, depth),
            "require_statement" => match second().node {
                Node::Text(module) => Node::Require(module),
                _ => Node::Constant,
            },
            "module_definition" | "class_definition" | "struct_definition" | "union_definition" | "enum_definition"
            | "lib_definition" | "annotation_definition" => {
                Expr::opened(second(), self.crystal_attempt(rest(2), line, end, depth))
            }
            "alias_declaration" if self.is_ruby() => {
                let of = parts.get(2).map_or_else(|| Expr::nothing(line, line), |of| self.crystal_nested(*of, depth));
                Expr::alias(second(), of)
            }
            "alias_declaration" | "type_declaration" | "visible_definition" => return second(),
            "method_declaration" if parts.len() > 3 => {
                Node::Method(Box::new(second()), Box::new(self.crystal_value(rest(3), depth)))
            }
            "method_declaration" | "fun_declaration" => Node::Method(Box::new(second()), Box::new(Expr::nothing(line, line))),
            "method_definition" | "fun_definition" | "macro_definition" => {
                let body = rest(if parts.get(2).is_some_and(|part| self.kind(*part) == "bounds") { 3 } else { 2 });
                let body = Box::new(self.crystal_attempt(body, line, end, depth));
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
    fn crystal_written(&self, parts: &[u32], depth: u32) -> Expr {
        let Some((first, more)) = parts.split_first() else { return Expr::nothing(1, 1) };
        let mut name = match self.kind(*first) {
            "name_stem" => {
                let text = String::from_utf8_lossy(self.text(*first)).into_owned();
                Expr::new(Node::Written(text, Vec::new()), self.line(*first), self.end_line(*first))
            }
            _ => self.crystal_nested(*first, depth),
        };
        for part in more.iter().copied() {
            name = if self.kind(part) == "glued_expression" {
                let items = self.crystal_items(&self.children(part), depth);
                Expr::glued(name, &hole(&items), items, self.end_line(part))
            } else {
                Expr::glued(name, &String::from_utf8_lossy(self.text(part)), Vec::new(), self.end_line(part))
            };
        }
        name
    }

    fn crystal_arms(&self, parts: &[u32], arms: &mut Vec<(Option<Expr>, Expr)>, depth: u32) {
        for part in parts.iter().copied() {
            let inner = self.children(part);
            let (line, end) = (self.line(part), self.end_line(part));
            match self.kind(part) {
                "elsif_clause" | "when_clause" if inner.len() > 1 => {
                    let test = self.crystal_nested(inner[1], depth);
                    let test = if self.is_ruby() && self.kind(inner[0]) == "in" { test.pattern() } else { test };
                    arms.push((Some(test), self.crystal_body(&inner[2..], line, end, depth)));
                }
                "else_clause" => arms.push((None, self.crystal_body(&inner, line, end, depth))),
                _ => {}
            }
        }
    }
}
