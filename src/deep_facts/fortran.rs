//! Fortran facts off the CST, statement by statement.
//!
//! The record is the one `src/parser/fortran.rs` writes from tokens. A
//! declaration writes no event, only its initialisers do; what it declares
//! with bounds is an array, so `A( I, J )` names `a` and does not call it.

use super::*;
use crate::parser::fortran::{call_value, merged, MAX_DEPTH};
use std::cell::Cell;
use std::collections::HashSet;

#[derive(Default)]
pub(crate) struct Reader {
    /// The arrays declared so far, one set per open procedure.
    arrays: Vec<HashSet<String>>,
    /// The labels of the loops that are open (`DO 10 ...`), innermost last.
    loops: Vec<String>,
    /// Inside `INTERFACE` or a `TYPE` definition, which declare and run
    /// nothing: the word after the `END` that closes it.
    declaring: Option<&'static str>,
    /// How deep the argument lists being read are nested.
    depth: Cell<u32>,
}

/// One step of `A( I )%B( J )`.
enum Part {
    Name(String, u32),
    Args(u32),
}

impl<'a> Walker<'a> {
    pub(crate) fn run_fortran(&mut self) {
        if !self.nodes.is_empty() {
            let mut reader = Reader { arrays: vec![HashSet::new()], ..Reader::default() };
            let root = self.stack[0].node;
            self.fortran_body(root, &mut reader);
        }
        let line = self.line_starts.len() as u32;
        while self.stack.len() > 1 {
            self.fortran_close(line);
        }
        self.facts.lines = line;
        self.facts.symbols[0].end_line = line;
    }

    /// The statements among the children of a block. A labeled loop joins after
    /// the statement that carries its label, or where the block ends.
    fn fortran_body(&mut self, id: u32, reader: &mut Reader) {
        let outer = reader.loops.len();
        let mut label = None;
        for child in self.children(id) {
            match self.kind(child) {
                "label" => label = Some(self.text_string(child)),
                "newline" | "construct_name" => {}
                _ => {
                    self.fortran_statement(child, reader);
                    while reader.loops.len() > outer && reader.loops.last() == label.as_ref() {
                        reader.loops.pop();
                        self.event("[\"j\"]");
                    }
                    label = None;
                }
            }
        }
        if self.kind(id) != "program" {
            while reader.loops.len() > outer {
                reader.loops.pop();
                self.event("[\"j\"]");
            }
        }
    }

    fn fortran_statement(&mut self, id: u32, reader: &mut Reader) {
        let line = self.line(id);
        let kind = self.kind(id);
        if let Some(what) = reader.declaring {
            if kind == "end_statement" && self.fortran_end_word(id) == what {
                reader.declaring = None;
            }
            return;
        }
        match kind {
            "module_statement" | "program_statement" => {
                let Some(name) = self.child_of_kind(id, "identifier").map(|name| self.fortran_name(name)) else { return };
                let index = self.add_symbol(name, String::new(), KIND_MODULE, line, Vec::new());
                reader.loops.clear();
                reader.arrays.push(HashSet::new());
                let (class, receiver) = (String::new(), String::new());
                self.stack.push(Frame { node: id, symbol: index, class, receiver, container: true, defines: Some(index) });
            }
            "subroutine_statement" | "function_statement" | "entry_statement" => {
                let Some(name) = self.child_of_kind(id, "identifier").map(|name| self.fortran_name(name)) else { return };
                let params = self.child_of_kind(id, "parameter_list").map_or_else(Vec::new, |list| self.fortran_names(list));
                let index = self.add_symbol(name, String::new(), KIND_FUNCTION, line, params);
                if kind != "entry_statement" {
                    reader.loops.clear();
                    reader.arrays.push(HashSet::new());
                    let (class, receiver) = (String::new(), String::new());
                    self.stack.push(Frame { node: id, symbol: index, class, receiver, container: false, defines: Some(index) });
                }
            }
            "end_statement" => {
                let what = self.fortran_end_word(id);
                if matches!(&what[..], "" | "subroutine" | "function" | "procedure" | "module" | "program") && self.stack.len() > 1 {
                    reader.loops.clear();
                    reader.arrays.pop();
                    self.fortran_close(self.end_line(id));
                }
            }
            "interface_statement" => reader.declaring = Some("interface"),
            "type_statement" => reader.declaring = Some("type"),
            "declaration" | "attribute_statement" | "common_statement" => self.fortran_declaration(id, line, reader),
            "parameter_statement" => {
                if let Some(block) = self.child_of_kind(id, "parameter_block") {
                    self.fortran_bindings(block, line, reader);
                }
            }
            "associate_statement" => {
                if let Some(list) = self.child_of_kind(id, "argument_list") {
                    self.fortran_bindings(list, line, reader);
                }
                self.fortran_body(id, reader);
            }
            "block_statement" => self.fortran_body(id, reader),
            "if_statement" | "where_statement" => self.fortran_branch(id, line, reader),
            "do_statement" | "labeled_do_statement" => self.fortran_loop(id, line, reader),
            "select_statement" => {
                self.fortran_condition(id, line, reader);
                let mut mark = "[\"b\"]";
                for case in self.children(id) {
                    if self.kind(case) == "case_clause" {
                        self.event(mark);
                        mark = "[\"e\"]";
                        if self.child_of_kind(case, "default").is_some() {
                            self.event("[\"f\"]");
                        }
                        self.fortran_body(case, reader);
                    }
                }
                self.event("[\"j\"]");
            }
            "call_statement" => {
                let Some(callee) = self.fortran_operand(id) else { return };
                let mut parts = self.fortran_parts(callee);
                let args = match parts.last() {
                    Some(Part::Args(list)) => Some(*list),
                    _ => None,
                };
                if args.is_some() {
                    parts.pop();
                }
                let value = self.fortran_called(self.fortran_path(&parts), self.line(callee), args, reader);
                self.event(&format!("[\"x\",{line},{value}]"));
            }
            "io_statement" => self.fortran_transfer(id, line, reader),
            "use_statement" => self.fortran_use(id, line),
            "include_statement" => {
                if let Some(file) = self.child_of_kind(id, "string") {
                    let module = self.text_string(file).trim_matches(|ch| matches!(ch, '"' | '\'')).to_string();
                    self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
                }
            }
            "assignment_statement" => {
                let Some(expression) = self.fortran_operand(id) else { return };
                if !self.fortran_binding(expression, line, reader) {
                    self.fortran_value(expression, line, reader);
                }
            }
            _ => {}
        }
    }

    /// Ends the open procedure at `line`.
    fn fortran_close(&mut self, line: u32) {
        if let Some(index) = self.stack.pop().and_then(|frame| frame.defines) {
            self.facts.symbols[index].end_line = line;
        }
    }

    /// The word after `END`, empty when it stands alone.
    fn fortran_end_word(&self, id: u32) -> String {
        self.child_of_kind(id, "end_kind").map_or_else(String::new, |kind| self.fortran_name(kind))
    }

    fn fortran_name(&self, id: u32) -> String {
        self.text_string(id).to_ascii_lowercase()
    }

    fn fortran_names(&self, id: u32) -> Vec<String> {
        let children = self.children(id).into_iter();
        children.filter(|child| self.kind(*child) == "identifier").map(|child| self.fortran_name(child)).collect()
    }

    /// The first child that is an expression: a node, a name or a constant.
    fn fortran_operand(&self, id: u32) -> Option<u32> {
        self.children(id).into_iter().find(|child| {
            self.node(*child).first_child != NONE || matches!(self.kind(*child), "identifier" | "number" | "string")
        })
    }

    fn fortran_condition(&mut self, id: u32, line: u32, reader: &Reader) {
        if let Some(condition) = self.child_of_kind(id, "paren_expression") {
            self.fortran_value(condition, line, reader);
        }
    }

    /// `IF` and `WHERE`: a block with its other arms, one statement, or the
    /// three labels of an arithmetic `IF`, which branch away.
    fn fortran_branch(&mut self, id: u32, line: u32, reader: &mut Reader) {
        self.fortran_condition(id, line, reader);
        if self.child_of_kind(id, "arithmetic_labels").is_some() {
            return;
        }
        self.event("[\"b\"]");
        self.fortran_body(id, reader);
        for arm in self.children(id) {
            if !matches!(self.kind(arm), "else_clause" | "elsewhere_clause") {
                continue;
            }
            self.event("[\"e\"]");
            let test = self.child_of_kind(arm, "if_then").unwrap_or(arm);
            if self.child_of_kind(test, "paren_expression").is_some() {
                self.fortran_condition(test, self.line(arm), reader);
            } else {
                self.event("[\"f\"]");
            }
            self.fortran_body(arm, reader);
        }
        self.event("[\"j\"]");
    }

    fn fortran_loop(&mut self, id: u32, line: u32, reader: &mut Reader) {
        let header = self.child_of_kind(id, "do_header");
        let counted = header.and_then(|header| {
            Some((header, self.child_of_kind(header, "identifier")?, self.child_of_kind(header, "=")?))
        });
        match counted {
            Some((header, name, equal)) => {
                self.event("[\"b\"]");
                let mut items = self.fortran_items(header);
                items[0].retain(|part| self.node(*part).start > self.node(equal).start);
                let bounds: Vec<String> = items.iter().map(|item| self.fortran_merge(item, reader)).collect();
                let name = self.fortran_name(name);
                self.event(&format!("[\"a\",{line},[\"{name}\"],[\"t\",[{}]],0]", bounds.join(",")));
            }
            None => {
                if let Some(header) = header {
                    self.fortran_condition(header, line, reader);
                }
                self.event("[\"b\"]");
            }
        }
        if let Some(label) = self.child_of_kind(id, "number") {
            reader.loops.push(self.text_string(label));
            return;
        }
        self.fortran_body(id, reader);
        self.event("[\"j\"]");
    }
    fn fortran_declaration(&mut self, id: u32, line: u32, reader: &mut Reader) {
        // `DIMENSION( 3 ) :: A` bounds every name, as a statement or an attribute.
        let clause = self.child_of_kind(id, "attribute_clause");
        let mut all = clause.is_some_and(|clause| {
            self.children(clause).into_iter().any(|attribute| self.fortran_name(attribute).starts_with("dimension"))
        });
        if self.kind(id) == "attribute_statement" {
            let name = self.child_of_kind(id, "attribute_name").map_or_else(String::new, |name| self.fortran_name(name));
            if !matches!(&name[..], "dimension" | "allocatable" | "pointer" | "target") {
                return;
            }
            all = self.child_of_kind(id, "paren_expression").is_some();
        }
        let list = self.child_of_kind(id, "entity_list").unwrap_or(id);
        for entity in self.children(list) {
            let Some(name) = self.child_of_kind(entity, "identifier").filter(|_| self.kind(entity) == "entity") else { continue };
            let name = self.fortran_name(name);
            if all || self.child_of_kind(entity, "paren_expression").is_some() {
                if let Some(arrays) = reader.arrays.last_mut() {
                    arrays.insert(name.clone());
                }
            }
            let parts = self.children(entity);
            if let Some(equal) = parts.iter().position(|part| matches!(self.kind(*part), "=" | "=>")) {
                let value = self.fortran_merge(&parts[equal + 1..], reader);
                let weak = u8::from(self.child_of_kind(entity, "paren_expression").is_some());
                self.event(&format!("[\"a\",{line},[\"{name}\"],{value},{weak}]"));
            }
        }
    }

    /// `ONE = 1.0, TWO = 2.0`: each item binds its name.
    fn fortran_bindings(&mut self, list: u32, line: u32, reader: &Reader) {
        for item in self.children(list) {
            self.fortran_binding(item, line, reader);
        }
    }

    /// `A( I )%B = VALUE`, false when the expression assigns to no name.
    fn fortran_binding(&mut self, id: u32, line: u32, reader: &Reader) -> bool {
        let Some((target, value)) = self.fortran_sides(id) else { return false };
        let parts = self.fortran_parts(target);
        if !matches!(parts.first(), Some(Part::Name(..))) {
            return false;
        }
        // `A( F( I ) ) = 0` calls `f` before it stores.
        let mut calls = Vec::new();
        for part in &parts {
            if let Part::Args(list) = part {
                self.fortran_subscripts(*list, reader, &mut calls);
            }
        }
        let calls = merged(calls);
        if calls != "0" {
            self.event(&format!("[\"x\",{line},{calls}]"));
        }
        let name = self.fortran_path(&parts);
        let value = self.fortran_merge(&[value], reader);
        let weak = u8::from(matches!(parts.last(), Some(Part::Args(_))));
        self.event(&format!("[\"a\",{line},[\"{name}\"],{value},{weak}]"));
        true
    }

    /// Both sides of an `=` or `=>` node.
    fn fortran_sides(&self, id: u32) -> Option<(u32, u32)> {
        match (self.kind(id), &self.children(id)[..]) {
            ("assignment", [target, _, value]) => Some((*target, *value)),
            _ => None,
        }
    }

    /// The steps of a name with its subscripts and components, empty when the
    /// node is something else.
    fn fortran_parts(&self, id: u32) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut at = id;
        loop {
            match (self.kind(at), &self.children(at)[..]) {
                ("identifier", _) => {
                    parts.push(Part::Name(self.fortran_name(at), self.line(at)));
                    break;
                }
                ("call", [base, list]) => {
                    parts.push(Part::Args(*list));
                    at = *base;
                }
                ("member_access", [base, _, name]) => {
                    parts.push(Part::Name(self.fortran_name(*name), self.line(*name)));
                    at = *base;
                }
                _ => return Vec::new(),
            }
        }
        parts.reverse();
        parts
    }

    fn fortran_path(&self, parts: &[Part]) -> String {
        let names: Vec<&str> = parts
            .iter()
            .filter_map(|part| match part {
                Part::Name(name, _) => Some(&name[..]),
                Part::Args(_) => None,
            })
            .collect();
        names.join(".")
    }

    fn fortran_value(&mut self, id: u32, line: u32, reader: &Reader) {
        let value = self.fortran_merge(&[id], reader);
        if value != "0" {
            self.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn fortran_merge(&mut self, ids: &[u32], reader: &Reader) -> String {
        let mut atoms = Vec::new();
        self.fortran_atoms(ids, reader, &mut atoms);
        merged(atoms)
    }

    /// What an expression names, in order. Every operator combines its sides,
    /// so the tree is walked and not recursed into: a sum may have any length.
    fn fortran_atoms(&mut self, ids: &[u32], reader: &Reader, atoms: &mut Vec<String>) {
        let mut pending: Vec<u32> = ids.iter().rev().copied().collect();
        while let Some(id) = pending.pop() {
            let parts = self.fortran_parts(id);
            if !parts.is_empty() {
                self.fortran_reference(parts, reader, atoms);
                continue;
            }
            let mut children = self.children(id);
            let kind = self.kind(id);
            if kind.starts_with("paren") || kind.ends_with("_constructor") {
                // `[ REAL :: 1, 2 ]` is typed, and `( A( I ), I = 1, N )` runs
                // over its last items.
                if let Some(colon) = children.iter().position(|child| self.kind(*child) == "::") {
                    children.drain(..=colon);
                }
                if let Some(index) = children.iter().position(|child| self.fortran_sides(*child).is_some()) {
                    children.truncate(index);
                }
            }
            pending.extend(children.into_iter().rev());
        }
    }

    /// A path, or a call when its parentheses are neither an array's nor a
    /// substring's.
    fn fortran_reference(&mut self, parts: Vec<Part>, reader: &Reader, atoms: &mut Vec<String>) {
        let mut path = String::new();
        let mut line = 0;
        let mut inner = Vec::new();
        let count = parts.len();
        for (index, part) in parts.into_iter().enumerate() {
            match part {
                Part::Name(name, at) => {
                    if !path.is_empty() {
                        path.push('.');
                    }
                    path.push_str(&name);
                    line = at;
                }
                Part::Args(list) => {
                    let array = index + 1 < count
                        || reader.arrays.iter().any(|arrays| arrays.contains(&path))
                        || self.child_of_kind(list, "subscript_range").is_some();
                    if !array {
                        let value = self.fortran_called(path, line, Some(list), reader);
                        atoms.push(value);
                        atoms.append(&mut inner);
                        return;
                    }
                    self.fortran_subscripts(list, reader, &mut inner);
                }
            }
        }
        atoms.push(format!("[\"n\",\"{path}\"]"));
        atoms.append(&mut inner);
    }

    /// A subscript picks an element and is not the value read; the calls in it
    /// still run.
    fn fortran_subscripts(&mut self, list: u32, reader: &Reader, atoms: &mut Vec<String>) {
        if reader.depth.get() >= MAX_DEPTH {
            return;
        }
        reader.depth.set(reader.depth.get() + 1);
        for item in self.fortran_items(list) {
            let mut inner = Vec::new();
            self.fortran_atoms(&item, reader, &mut inner);
            atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
        }
        reader.depth.set(reader.depth.get() - 1);
    }

    fn fortran_called(&mut self, path: String, line: u32, list: Option<u32>, reader: &Reader) -> String {
        let index = self.push_call(path.clone(), line);
        let args = list.map_or_else(Vec::new, |list| self.fortran_args(list, reader));
        call_value(index, &path, &args)
    }

    /// The items of a list between its commas, brackets left out.
    fn fortran_items(&self, list: u32) -> Vec<Vec<u32>> {
        let mut items = vec![Vec::new()];
        for child in self.children(list) {
            match self.kind(child) {
                "(" | ")" => {}
                "," => items.push(Vec::new()),
                _ => items.last_mut().expect("a list has a last item").push(child),
            }
        }
        items.retain(|item| !item.is_empty());
        items
    }

    fn fortran_args(&mut self, list: u32, reader: &Reader) -> Vec<String> {
        if reader.depth.get() >= MAX_DEPTH {
            return Vec::new();
        }
        reader.depth.set(reader.depth.get() + 1);
        let mut args = Vec::new();
        for item in self.fortran_items(list) {
            let named = self.fortran_sides(item[0]).filter(|(name, _)| self.kind(*name) == "identifier");
            args.push(match named {
                Some((name, value)) => {
                    let value = self.fortran_merge(&[value], reader);
                    format!("[\"k\",\"{}\",{value}]", self.fortran_name(name))
                }
                None => self.fortran_merge(&item, reader),
            });
        }
        reader.depth.set(reader.depth.get() - 1);
        args
    }

    /// `WRITE( 6, * ) A` passes what it writes; `READ( 5, * ) A` assigns it.
    fn fortran_transfer(&mut self, id: u32, line: u32, reader: &Reader) {
        let children = self.children(id);
        let word = self.fortran_name(children[0]);
        let mut items: Vec<u32> = children[1..].iter().copied().filter(|child| self.kind(*child) != ",").collect();
        let control = if items.is_empty() { None } else { Some(items.remove(0)) };
        let index = self.push_call(word.clone(), line);
        let mut args = match control {
            Some(list) if self.kind(list) == "io_control_list" => self.fortran_args(list, reader),
            Some(format) => vec![self.fortran_merge(&[format], reader)],
            None => Vec::new(),
        };
        let mut targets = Vec::new();
        for item in items {
            if word != "read" {
                args.push(self.fortran_merge(&[item], reader));
                continue;
            }
            let mut names = Vec::new();
            self.fortran_atoms(&[item], reader, &mut names);
            targets.extend(names.iter().filter_map(|atom| atom.strip_prefix("[\"n\",")?.strip_suffix(']').map(str::to_string)));
        }
        let value = call_value(index, &word, &args);
        if targets.is_empty() {
            self.event(&format!("[\"x\",{line},{value}]"));
        } else {
            self.event(&format!("[\"a\",{line},[{}],{value},1]", targets.join(",")));
        }
    }

    /// `USE [, INTRINSIC ::] M [, ONLY: A, B => C]`.
    fn fortran_use(&mut self, id: u32, line: u32) {
        let mut names = self.children(id);
        names.retain(|child| matches!(self.kind(*child), "identifier" | "use_rename"));
        let Some(module) = names.first().map(|name| self.fortran_name(*name)) else { return };
        if self.child_of_kind(id, "only").is_none() {
            let alias = module.clone();
            self.facts.imports.push(Import { line, module: module.clone(), alias, kind: IMPORT_MODULE, ..Import::default() });
        }
        for &item in &names[1..] {
            let pair = if self.kind(item) == "use_rename" { self.fortran_names(item) } else { vec![self.fortran_name(item)] };
            if let (Some(alias), Some(name)) = (pair.first().cloned(), pair.last().cloned()) {
                self.facts.imports.push(Import { line, module: module.clone(), name, alias, kind: IMPORT_MODULE });
            }
        }
    }
}
