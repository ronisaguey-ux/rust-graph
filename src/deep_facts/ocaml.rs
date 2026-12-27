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
        for idx in 0..n_lines {
            let raw = lines[idx];
            if !source_lines[idx].is_ascii() {
                let tr = raw.trim();
                if let Some(rest) = tr.strip_prefix("let ") {
                    if let Some((lhs, _)) = rest.split_once('=') {
                        let nm = lhs.trim().split_whitespace().next().unwrap_or("");
                        let ln32 = (idx + 1) as u32;
                        let val = collect_oc_val(&lines, idx, idx + 1, false);
                        let target_si = self.facts.symbols.iter().position(|s| s.name == nm && (s.line as i32 - ln32 as i32).abs() <= 1).unwrap_or(top_si);
                        extra_sym.push((target_si, format!(r#"["r",{ln32},{val},0]"#)));
                    }
                }
            }
        }

        for (idx, &raw) in lines.iter().enumerate() {
            let tr = raw.trim();
            let rest_opt = tr.strip_prefix("module ").or_else(|| tr.strip_prefix("let module "));
            if let Some(rest) = rest_opt {
                if let Some((lhs, rhs)) = rest.split_once('=') {
                    let name = lhs.trim();
                    // `module Vars =` may leave its functor to the next line.
                    let rtr = Some(rhs.trim())
                        .filter(|rhs| !rhs.is_empty())
                        .unwrap_or_else(|| lines[idx + 1..].iter().map(|line| line.trim()).find(|line| !line.is_empty()).unwrap_or(""));
                    if !name.is_empty()
                        && name.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                        && rtr.contains('(')
                    {
                        if let Some((before_p, _)) = rtr.split_once('(') {
                            let fpath = before_p.trim();
                            let ty = fpath.rsplit('.').next().unwrap_or(fpath).trim();
                            if !ty.is_empty()
                                && ty.bytes().all(|ch| ch.is_ascii_alphanumeric() || ch == b'_')
                            {
                                self.facts.vars.push((name.to_string(), ty.to_string()));
                            }
                        }
                    }
                }
            }
        }

        if !extra_top.is_empty() {
            let mut hit_any = false;
            for sym in &mut self.facts.symbols {
                if sym.name.is_empty() {
                    hit_any = true;
                    for ev in &extra_top {
                        if !sym.events.is_empty() { sym.events.push(','); }
                        sym.events.push_str(ev);
                    }
                }
            }
            if !hit_any {
                let sym = &mut self.facts.symbols[top_si];
                for ev in &extra_top {
                    if !sym.events.is_empty() { sym.events.push(','); }
                    sym.events.push_str(ev);
                }
            }
        }
        for (si, ev) in extra_sym {
            if let Some(sym) = self.facts.symbols.get_mut(si) {
                if !sym.events.is_empty() { sym.events.push(','); }
                sym.events.push_str(&ev);
            }
        }
    }
}
