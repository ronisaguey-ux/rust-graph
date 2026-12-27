//! OCaml off the CST: the tree `src/parser/ocaml.rs` builds from tokens.
//!
//! What the tree means is in `src/parser/ocaml_record.rs`, for both readers.

use super::*;
use crate::parser::fortran::MAX_DEPTH;
use crate::parser::ocaml_record::Writer;
use crate::parser::ocaml_tree::{
    binding, block, chain, class_type, field, group, label_name, list, member, opened, operator_name, packed, params, pattern, Arm, Binding, Bit,
    Class, Expr, Module, Mould, Node, Part, Pattern, Piece, Shape,
};

impl Walker<'_> {
    pub(crate) fn run_ocaml(&mut self) {
        let line = self.line_starts.len() as u32;
        if !self.nodes.is_empty() {
            let items = self.ocaml_items(self.stack[0].node, 0);
            Writer::write(self, &items);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    fn ocaml_find(&self, parts: &[u32], kind: &str) -> Option<u32> {
        parts.iter().copied().find(|part| self.kind(*part) == kind)
    }

    /// The first sequence among `parts`.
    fn ocaml_value(&self, parts: &[u32], depth: u32) -> Option<Expr> {
        self.ocaml_find(parts, "sequence").map(|value| self.ocaml_sequence(value, depth))
    }

    // ---- structure ----

    fn ocaml_items(&self, id: u32, depth: u32) -> Vec<Expr> {
        if depth >= MAX_DEPTH {
            return Vec::new();
        }
        self.children(id).into_iter().filter_map(|item| self.ocaml_item(item, depth + 1)).collect()
    }

    fn ocaml_item(&self, id: u32, depth: u32) -> Option<Expr> {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        let node = match self.kind(id) {
            "let_definition" => {
                let made = self.ocaml_bound(id, depth);
                return Some(match self.ocaml_value(&parts, depth) {
                    Some(rest) => block(vec![made, rest], line),
                    None => made,
                });
            }
            "expression_statement" => return Some(self.ocaml_sequence(id, depth)),
            kind @ ("open_statement" | "include_statement") => {
                let shape = self.ocaml_shape(self.ocaml_find(&parts, "module_expression")?, depth);
                return Some(opened(shape, kind == "include_statement", line, end));
            }
            "module_definition" => return self.ocaml_joined(id, &|part, line| self.ocaml_module(part, false, line, depth)),
            "module_type_definition" => return self.ocaml_joined(id, &|part, line| self.ocaml_module(part, true, line, depth)),
            "class_definition" => return self.ocaml_joined(id, &|part, line| self.ocaml_class(part, line, depth)),
            "class_type_definition" => {
                return self.ocaml_joined(id, &|part, line| {
                    let parts = self.children(part);
                    let name = self.text_string(self.ocaml_find(&parts, "identifier")?);
                    let types = self.children(self.ocaml_find(&parts, "type_expression")?);
                    let body = types.into_iter().rev().find(|part| self.kind(*part) == "class_object");
                    let body = body.map_or_else(|| Expr::nothing(line, line), |body| self.ocaml_object(body, depth));
                    Some(class_type(name, body, line, self.end_line(part)))
                })
            }
            "external_definition" => Node::External(self.ocaml_value_name(&parts)?),
            "val_specification" => Node::Declared(self.ocaml_value_name(&parts)?),
            _ => return None,
        };
        Some(Expr::new(node, line, end))
    }

    /// What `read` makes of each binding between the `and`s.
    fn ocaml_joined(&self, id: u32, read: &dyn Fn(u32, u32) -> Option<Expr>) -> Option<Expr> {
        let mut start = self.line(id);
        let mut out = Vec::new();
        for part in self.children(id) {
            match self.kind(part) {
                "and" => start = self.line(part),
                "module_binding" | "class_binding" | "class_type_binding" => out.extend(read(part, start)),
                _ => {}
            }
        }
        match out.len() {
            0 | 1 => out.pop(),
            _ => Some(Expr::new(Node::Structure(out), self.line(id), self.end_line(id))),
        }
    }

    fn ocaml_value_name(&self, parts: &[u32]) -> Option<String> {
        let name = self.ocaml_find(parts, "identifier").map(|name| self.text_string(name));
        name.or_else(|| self.ocaml_find(parts, "operator_name").map(|name| self.ocaml_operator_name(name)))
    }

    fn ocaml_operator_name(&self, id: u32) -> String {
        let mut leaves = Vec::new();
        for part in self.children(id) {
            match self.children(part) {
                inner if inner.is_empty() => leaves.push(part),
                inner => leaves.extend(inner),
            }
        }
        let inner = leaves.get(1..leaves.len().saturating_sub(1)).unwrap_or_default();
        operator_name(inner.iter().map(|leaf| self.text(*leaf)))
    }

    /// What a `let` binds or opens.
    fn ocaml_bound(&self, id: u32, depth: u32) -> Expr {
        let (mut start, line) = (self.line(id), self.line(id));
        let (mut list, mut end) = (Vec::new(), line);
        for part in self.children(id) {
            match self.kind(part) {
                "and" => start = self.line(part),
                "binding" => {
                    end = self.end_line(part);
                    list.push(self.ocaml_binding(part, start, depth));
                }
                "open_statement" | "module_definition" | "external_definition" | "class_definition" | "class_type_definition" => {
                    let mut made = self.ocaml_item(part, depth).unwrap_or_else(|| Expr::nothing(line, self.end_line(part)));
                    made.line = line;
                    return made;
                }
                "exception_definition" | "type_definition" => return Expr::nothing(line, self.end_line(part)),
                _ => {}
            }
        }
        Expr::new(Node::Let(list), line, end)
    }

    fn ocaml_binding(&self, id: u32, line: u32, depth: u32) -> Binding {
        let parts = self.children(id);
        let bits = self.ocaml_find(&parts, "pattern").map_or_else(Vec::new, |bits| self.ocaml_bits(bits, depth));
        binding(bits, self.ocaml_value(&parts, depth), line, self.end_line(id))
    }

    fn ocaml_module(&self, id: u32, kind: bool, line: u32, depth: u32) -> Option<Expr> {
        let parts = self.children(id);
        let name = parts.iter().find(|part| matches!(self.kind(**part), "value_name" | "identifier" | "_"))?;
        let given = parts.iter().position(|part| matches!(self.kind(*part), "=" | ":="))?;
        let shape = self.ocaml_find(&parts[given..], "module_expression").map(|shape| self.ocaml_shape(shape, depth));
        let module = Module { name: self.text_string(*name), kind, shape: shape.unwrap_or_default() };
        Some(Expr::new(Node::Module(Box::new(module)), line, self.end_line(id)))
    }

    /// A module expression or a module type.
    fn ocaml_shape(&self, id: u32, depth: u32) -> Shape {
        let mut shape = Shape::default();
        if depth >= MAX_DEPTH {
            return shape;
        }
        for (at, part) in self.children(id).into_iter().enumerate() {
            let inner = || {
                let made = self.ocaml_find(&self.children(part), "module_expression");
                made.map_or_else(Shape::default, |made| self.ocaml_shape(made, depth + 1))
            };
            match self.kind(part) {
                "value_name" | "identifier" if at == 0 => shape.path = Some(self.text_string(part)),
                "value_name" | "identifier" => shape.path = shape.path.map(|path| format!("{path}.{}", self.text_string(part))),
                "structure" | "signature" => shape.items = self.ocaml_items(part, depth + 1),
                "module_argument" if at == 0 => shape = self.ocaml_argument(part, depth + 1),
                "module_argument" => shape.give(self.ocaml_argument(part, depth + 1), self.line(part), self.end_line(part)),
                "functor_expression" | "module_type_of" => shape = inner(),
                // What a functor's type gives.
                "module_expression" => shape = self.ocaml_shape(part, depth + 1),
                _ => {}
            }
        }
        shape
    }

    /// `(M : S)`, `(val e : S)`, `()`
    fn ocaml_argument(&self, id: u32, depth: u32) -> Shape {
        let parts = self.children(id);
        match parts.get(1).map(|part| self.kind(*part)) {
            Some("val") => Shape { given: self.ocaml_value(&parts, depth).into_iter().collect(), ..Shape::default() },
            Some("module_expression") => self.ocaml_shape(parts[1], depth),
            _ => Shape::default(),
        }
    }

    // ---- classes ----

    fn ocaml_class(&self, id: u32, line: u32, depth: u32) -> Option<Expr> {
        let parts = self.children(id);
        let name = self.text_string(self.ocaml_find(&parts, "identifier")?);
        self.ocaml_find(&parts, "=")?;
        let bits = self.ocaml_find(&parts, "pattern").map_or_else(Vec::new, |bits| self.ocaml_bits(bits, depth));
        let body = self.ocaml_find(&parts, "expression").map(|body| self.ocaml_sequence(body, depth));
        let body = body.unwrap_or_else(|| Expr::nothing(line, line));
        Some(Expr::new(Node::Class(Box::new(Class { name, params: params(bits), body })), line, self.end_line(id)))
    }

    fn ocaml_object(&self, id: u32, depth: u32) -> Expr {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        let own = self.ocaml_find(&parts, "pattern_group").and_then(|own| self.ocaml_group(own, depth).names.into_iter().next());
        let items = parts.into_iter().filter_map(|part| self.ocaml_member(part, depth + 1)).collect();
        Expr::new(Node::Object(own, items), line, end)
    }

    fn ocaml_member(&self, id: u32, depth: u32) -> Option<Expr> {
        let (parts, line) = (self.children(id), self.line(id));
        let node = match self.kind(id) {
            "initializer_clause" => return self.ocaml_value(&parts, depth),
            "inherit_clause" => Node::Inherit(Box::new(self.ocaml_sequence(self.ocaml_find(&parts, "expression")?, depth))),
            kind @ ("method_definition" | "instance_variable") => {
                let made = self.ocaml_binding(self.ocaml_find(&parts, "binding")?, line, depth);
                member(kind == "method_definition", made)?
            }
            _ => return None,
        };
        Some(Expr::new(node, line, self.end_line(id)))
    }

    // ---- patterns ----

    fn ocaml_pattern(&self, id: u32, depth: u32) -> Pattern {
        pattern(self.ocaml_bits(id, depth), self.line(id))
    }

    fn ocaml_bits(&self, id: u32, depth: u32) -> Vec<Bit> {
        let bit = |part: u32| {
            let mould = match self.kind(part) {
                "identifier" => Mould::Word(self.text_string(part)),
                "operator_name" => Mould::Word(self.ocaml_operator_name(part)),
                "value_name" => Mould::Upper,
                "." => Mould::Dot,
                "#" => Mould::Hash,
                "~" | "?" => Mould::Mark,
                "label" | "optional_label" => Mould::Label(label_name(self.text(part))),
                "as" => Mould::As,
                "," | "|" | ".." | "::" | "-" | "-." | "+" | "+." | "lazy" | "exception" => Mould::Joint,
                "pattern_group" => Mould::Inner(self.ocaml_group(part, depth + 1)),
                "pattern_list" | "pattern_array" | "pattern_record" => Mould::Inner(self.ocaml_parts(part, depth + 1)),
                _ => Mould::Constant,
            };
            Bit { mould, line: self.line(part) }
        };
        self.children(id).into_iter().map(bit).collect()
    }

    /// `[a; b]`, `{ size = x; next }`
    fn ocaml_parts(&self, id: u32, depth: u32) -> Pattern {
        let mut out = Pattern::default();
        if depth < MAX_DEPTH {
            for part in self.children(id).into_iter().filter(|part| self.kind(*part) == "pattern_item") {
                // `{ size = x }` binds `x`.
                let inner = self.children(part).into_iter().rev().find(|part| self.kind(*part) == "pattern");
                out.bind(inner.map_or_else(Vec::new, |inner| self.ocaml_pattern(inner, depth).names));
            }
        }
        out
    }

    /// `(x : t)`, `(x = value)`, `(type a)`, `(module M : S)`, `()`
    fn ocaml_group(&self, id: u32, depth: u32) -> Pattern {
        let (parts, line) = (self.children(id), self.line(id));
        if depth >= MAX_DEPTH {
            return Pattern::default();
        }
        match parts.get(1).map(|part| self.kind(*part)) {
            Some("pattern") => {
                let made = self.ocaml_pattern(parts[1], depth);
                Pattern { default: self.ocaml_value(&parts, depth).map(Box::new), ..made }
            }
            // A type takes no value.
            Some("type" | ")") => Pattern { unit: true, line, ..Pattern::default() },
            _ => Pattern { line, ..Pattern::default() },
        }
    }

    // ---- values ----

    /// `a; let x = b in c`, or a value up to a `;`.
    fn ocaml_sequence(&self, id: u32, depth: u32) -> Expr {
        let line = self.line(id);
        if depth >= MAX_DEPTH {
            return Expr::nothing(line, line);
        }
        let (mut out, mut parts) = (Vec::new(), Vec::new());
        for part in self.children(id) {
            match self.kind(part) {
                ";" if parts.is_empty() => {}
                ";" => out.push(chain(std::mem::take(&mut parts), line)),
                "local_binding" => out.push(self.ocaml_bound(part, depth + 1)),
                _ => parts.push(self.ocaml_part(part, depth + 1)),
            }
        }
        if !parts.is_empty() {
            out.push(chain(parts, line));
        }
        block(out, line)
    }

    fn ocaml_part(&self, id: u32, depth: u32) -> Part {
        let line = self.line(id);
        let piece = match self.kind(id) {
            "identifier" => Piece::Word(self.text_string(id)),
            "operator_name" => Piece::Word(self.ocaml_operator_name(id)),
            "value_name" => Piece::Upper(self.text_string(id)),
            "." => Piece::Dot,
            "#" => Piece::Hash,
            "power_operator" if self.text(id).starts_with(b"#") => Piece::Hash,
            "~" | "?" => Piece::Mark,
            "label" | "optional_label" => Piece::Label(label_name(self.text(id))),
            "!" | "prefix_operator" | "lazy" | "assert" => Piece::Sign,
            "new" => Piece::New,
            "let_expression" => Piece::Value(self.ocaml_sequence(id, depth)),
            "_" | "true" | "false" | "type_variable" | "polymorphic_variant" | "number" | "string" | "char" | "bad_literal" => {
                Piece::Value(Expr::nothing(line, line))
            }
            _ if self.children(id).is_empty() => Piece::Operator(self.text_string(id)),
            _ => Piece::Value(self.ocaml_node(id, depth)),
        };
        Part { piece, line, end: self.end_line(id) }
    }

    /// A value that stands in brackets or starts with a keyword.
    fn ocaml_node(&self, id: u32, depth: u32) -> Expr {
        let (parts, line, end) = (self.children(id), self.line(id), self.end_line(id));
        let read = |part: u32| Box::new(self.ocaml_sequence(part, depth));
        let mut values = parts.iter().copied().filter(|part| matches!(self.kind(*part), "sequence" | "expression")).map(read);
        let mut value = || values.next().unwrap_or_else(|| Box::new(Expr::nothing(line, line)));
        let node = match self.kind(id) {
            "parenthesized" | "begin_block" if parts.len() <= 2 => Node::Unit,
            "parenthesized" => match self.ocaml_find(&parts, "first_class_module") {
                Some(module) => {
                    let shape = self.ocaml_find(&self.children(module), "module_expression").map(|shape| self.ocaml_shape(shape, depth));
                    return packed(shape.unwrap_or_default(), line, end);
                }
                None => return *value(),
            },
            "begin_block" => return *value(),
            "list" | "array" => return list(*value()),
            // The code of `[%name code]`. A type and a pattern say nothing.
            "extension" => match parts.get(2).map(|part| self.kind(*part)) {
                Some(":" | "?") => Node::Constant,
                _ => return block(self.ocaml_items(id, depth), line),
            },
            "record" => {
                let fields = parts.into_iter().filter(|part| self.kind(*part) == "record_item");
                return group(fields.map(|part| self.ocaml_field(part, depth)).collect(), line);
            }
            "class_object" => return self.ocaml_object(id, depth),
            "if_expression" => {
                let (test, then) = (value(), value());
                Node::If(test, then, values.next())
            }
            "match_expression" => Node::Match(value(), self.ocaml_arms(&parts, depth)),
            "try_expression" => Node::Try(value(), self.ocaml_arms(&parts, depth)),
            "function_expression" => Node::Function(self.ocaml_arms(&parts, depth)),
            "fun_expression" => {
                let bits = self.ocaml_find(&parts, "pattern").map_or_else(Vec::new, |bits| self.ocaml_bits(bits, depth));
                Node::Fun(params(bits), value())
            }
            "while_expression" => Node::While(value(), value()),
            "for_expression" => {
                let name = self.ocaml_find(&parts, "pattern").map_or_else(Pattern::default, |name| self.ocaml_pattern(name, depth));
                let over = group(vec![*value(), *value()], line);
                Node::For(name, Box::new(over), value())
            }
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `x = value`, `x : t :> u = value`, `x`
    fn ocaml_field(&self, id: u32, depth: u32) -> Expr {
        let mut parts = self.children(id);
        if let Some(value) = self.ocaml_find(&parts, "expression") {
            return self.ocaml_sequence(value, depth);
        }
        parts.retain(|part| !matches!(self.kind(*part), ":" | ":>" | "type_expression"));
        field(parts.into_iter().map(|part| self.ocaml_part(part, depth)).collect(), self.line(id))
    }

    fn ocaml_arms(&self, parts: &[u32], depth: u32) -> Vec<Arm> {
        let arms = parts.iter().filter(|part| self.kind(**part) == "match_arm");
        let arm = |arm: &u32| {
            let parts = self.children(*arm);
            let arrow = parts.iter().position(|part| self.kind(*part) == "->").unwrap_or(parts.len());
            let pattern = self.ocaml_find(&parts, "pattern").map_or_else(Pattern::default, |pattern| self.ocaml_pattern(pattern, depth));
            let value = self.ocaml_value(&parts[arrow..], depth).unwrap_or_else(|| Expr::nothing(self.line(*arm), self.line(*arm)));
            Arm { pattern, test: self.ocaml_value(&parts[..arrow], depth), value }
        };
        arms.map(arm).collect()
    }
}
