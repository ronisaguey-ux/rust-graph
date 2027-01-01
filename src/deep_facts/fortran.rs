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
    /// Whether an executable statement has been seen in each open unit.
    /// Statement functions are only valid before the first executable statement.
    executable: Vec<bool>,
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
            let mut reader = Reader {
                arrays: vec![HashSet::new()],
                executable: vec![false],
                ..Reader::default()
            };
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
        let mut child = self.node(id).first_child;
        while child != NONE {
            let next = self.node(child).next_sibling;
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
            child = next;
        }
        if self.kind(id) != "program" {
            while reader.loops.len() > outer {
                reader.loops.pop();
                self.event("[\"j\"]");
            }
        }
    }

    fn fortran_mark_executable(reader: &mut Reader) {
        if let Some(flag) = reader.executable.last_mut() {
            *flag = true;
        }
    }

    fn fortran_statement(&mut self, id: u32, reader: &mut Reader) {
        let line = self.line(id);
        let kind = self.kind(id);
        if let Some(what) = reader.declaring {
            if kind == "end_statement" && self.fortran_end_word_eq(id, what.as_bytes()) {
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
                reader.executable.push(false);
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
                    reader.executable.push(false);
                    let (class, receiver) = (String::new(), String::new());
                    self.stack.push(Frame { node: id, symbol: index, class, receiver, container: false, defines: Some(index) });
                }
            }
            "end_statement" => {
                if self.fortran_end_closes_unit(id) && self.stack.len() > 1 {
                    reader.loops.clear();
                    reader.arrays.pop();
                    reader.executable.pop();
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
                Self::fortran_mark_executable(reader);
                if let Some(list) = self.child_of_kind(id, "argument_list") {
                    self.fortran_bindings(list, line, reader);
                }
                self.fortran_body(id, reader);
            }
            "block_statement" => {
                Self::fortran_mark_executable(reader);
                self.fortran_body(id, reader);
            }
            "if_statement" | "where_statement" => {
                Self::fortran_mark_executable(reader);
                self.fortran_branch(id, line, reader);
            }
            "do_statement" | "labeled_do_statement" => {
                Self::fortran_mark_executable(reader);
                self.fortran_loop(id, line, reader);
            }
            "select_statement" => {
                Self::fortran_mark_executable(reader);
                self.fortran_condition(id, line, reader);
                let mut mark = "[\"b\"]";
                let mut case = self.node(id).first_child;
                while case != NONE {
                    let next = self.node(case).next_sibling;
                    if self.kind(case) == "case_clause" {
                        self.event(mark);
                        mark = "[\"e\"]";
                        if self.child_of_kind(case, "default").is_some() {
                            self.event("[\"f\"]");
                        }
                        self.fortran_body(case, reader);
                    }
                    case = next;
                }
                self.event("[\"j\"]");
            }
            "call_statement" => {
                Self::fortran_mark_executable(reader);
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
            "io_statement" => {
                Self::fortran_mark_executable(reader);
                self.fortran_transfer(id, line, reader);
            }
            "rewind_statement" | "return_statement" | "stop_statement" | "continue_statement" | "cycle_statement"
            | "exit_statement" | "go_statement" => {
                Self::fortran_mark_executable(reader);
            }
            "use_statement" => self.fortran_use(id, line),
            "include_statement" => {
                if let Some(file) = self.child_of_kind(id, "string") {
                    let module = self.text_string(file).trim_matches(|ch| matches!(ch, '"' | '\'')).to_string();
                    self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
                }
            }
            "assignment_statement" => {
                let Some(expression) = self.fortran_operand(id) else { return };
                let in_exec = reader.executable.last().copied().unwrap_or(false);
                if !in_exec && self.fortran_statement_function(id, expression, line, reader) {
                    return;
                }
                Self::fortran_mark_executable(reader);
                if !self.fortran_binding(expression, line, reader) {
                    self.fortran_value(expression, line, reader);
                }
            }
            _ => {}
        }
    }

    /// `CABS1( ZDUM ) = ABS( REAL( ZDUM ) ) + ABS( AIMAG( ZDUM ) )`: a
    /// statement function in the specification part of a program unit.
    fn fortran_statement_function(&mut self, stmt_id: u32, expr_id: u32, line: u32, reader: &Reader) -> bool {
        let Some((target, op, value)) = self.fortran_sides_with_op(expr_id) else { return false };
        if self.kind(op) != "=" {
            return false;
        }
        let parts = self.fortran_parts(target);
        let [Part::Name(name, _), Part::Args(list)] = &parts[..] else { return false };
        if reader.arrays.iter().any(|arrays| arrays.contains(name)) {
            return false;
        }
        let mut params = Vec::new();
        for item in self.fortran_items(*list) {
            if item.len() != 1 || self.kind(item[0]) != "identifier" {
                return false;
            }
            params.push(self.fortran_name(item[0]));
        }
        let index = self.add_symbol(name.clone(), String::new(), KIND_FUNCTION, line, params);
        self.stack.push(Frame {
            node: stmt_id,
            symbol: index,
            class: String::new(),
            receiver: String::new(),
            container: false,
            defines: Some(index),
        });
        let rhs = self.fortran_merge(&[value], reader);
        self.event(&format!("[\"r\",{line},{rhs}]"));
        self.fortran_close(self.end_line(stmt_id));
        true
    }

    /// Ends the open procedure at `line`.
    fn fortran_close(&mut self, line: u32) {
        if let Some(index) = self.stack.pop().and_then(|frame| frame.defines) {
            self.facts.symbols[index].end_line = line;
        }
    }

    fn fortran_end_word_eq(&self, id: u32, expected: &[u8]) -> bool {
        self.child_of_kind(id, "end_kind")
            .is_some_and(|kind| self.text(kind).eq_ignore_ascii_case(expected))
    }

    fn fortran_end_closes_unit(&self, id: u32) -> bool {
        let Some(kind) = self.child_of_kind(id, "end_kind") else { return true };
        let text = self.text(kind);
        text.eq_ignore_ascii_case(b"subroutine")
            || text.eq_ignore_ascii_case(b"function")
            || text.eq_ignore_ascii_case(b"procedure")
            || text.eq_ignore_ascii_case(b"module")
            || text.eq_ignore_ascii_case(b"program")
    }

    fn fortran_name(&self, id: u32) -> String {
        let bytes = self.text(id);
        match std::str::from_utf8(bytes) {
            Ok(s) => s.to_ascii_lowercase(),
            Err(_) => {
                let mut out = self.text_string(id);
                out.make_ascii_lowercase();
                out
            }
        }
    }

    fn fortran_names(&self, id: u32) -> Vec<String> {
        let mut names = Vec::new();
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.kind(child) == "identifier" {
                names.push(self.fortran_name(child));
            }
            child = self.node(child).next_sibling;
        }
        names
    }

    /// The first child that is an expression: a node, a name or a constant.
    fn fortran_operand(&self, id: u32) -> Option<u32> {
        let mut child = self.node(id).first_child;
        while child != NONE {
            if self.node(child).first_child != NONE || matches!(self.kind(child), "identifier" | "number" | "string") {
                return Some(child);
            }
            child = self.node(child).next_sibling;
        }
        None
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
        let mut arm = self.node(id).first_child;
        while arm != NONE {
            let next = self.node(arm).next_sibling;
            if matches!(self.kind(arm), "else_clause" | "elsewhere_clause") {
                self.event("[\"e\"]");
                let test = self.child_of_kind(arm, "if_then").unwrap_or(arm);
                if self.child_of_kind(test, "paren_expression").is_some() {
                    self.fortran_condition(test, self.line(arm), reader);
                } else {
                    self.event("[\"f\"]");
                }
                self.fortran_body(arm, reader);
            }
            arm = next;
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
        let mut all = false;
        if let Some(clause) = self.child_of_kind(id, "attribute_clause") {
            let mut attr = self.node(clause).first_child;
            while attr != NONE {
                let text = self.text(attr);
                if text.len() >= 9 && text[..9].eq_ignore_ascii_case(b"dimension") {
                    all = true;
                    break;
                }
                attr = self.node(attr).next_sibling;
            }
        }
        if self.kind(id) == "attribute_statement" {
            let Some(name_id) = self.child_of_kind(id, "attribute_name") else { return };
            let text = self.text(name_id);
            if !(text.eq_ignore_ascii_case(b"dimension")
                || text.eq_ignore_ascii_case(b"allocatable")
                || text.eq_ignore_ascii_case(b"pointer")
                || text.eq_ignore_ascii_case(b"target"))
            {
                return;
            }
            all = self.child_of_kind(id, "paren_expression").is_some();
        }
        let list = self.child_of_kind(id, "entity_list").unwrap_or(id);
        let mut entity = self.node(list).first_child;
        while entity != NONE {
            let next = self.node(entity).next_sibling;
            if self.kind(entity) == "entity" {
                if let Some(name_id) = self.child_of_kind(entity, "identifier") {
                    let name = self.fortran_name(name_id);
                    let has_paren = self.child_of_kind(entity, "paren_expression").is_some();
                    if all || has_paren {
                        if let Some(arrays) = reader.arrays.last_mut() {
                            arrays.insert(name.clone());
                        }
                    }
                    let mut eq_after = NONE;
                    let mut part = self.node(entity).first_child;
                    while part != NONE {
                        if matches!(self.kind(part), "=" | "=>") {
                            eq_after = self.node(part).next_sibling;
                            break;
                        }
                        part = self.node(part).next_sibling;
                    }
                    if eq_after != NONE {
                        let mut rhs = Vec::new();
                        let mut cur = eq_after;
                        while cur != NONE {
                            rhs.push(cur);
                            cur = self.node(cur).next_sibling;
                        }
                        let value = self.fortran_merge(&rhs, reader);
                        let weak = u8::from(has_paren);
                        self.event(&format!("[\"a\",{line},[\"{name}\"],{value},{weak}]"));
                    }
                }
            }
            entity = next;
        }
    }

    /// `ONE = 1.0, TWO = 2.0`: each item binds its name.
    fn fortran_bindings(&mut self, list: u32, line: u32, reader: &Reader) {
        let mut item = self.node(list).first_child;
        while item != NONE {
            let next = self.node(item).next_sibling;
            self.fortran_binding(item, line, reader);
            item = next;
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

    /// Both sides and operator of an `=` or `=>` node.
    fn fortran_sides_with_op(&self, id: u32) -> Option<(u32, u32, u32)> {
        if self.kind(id) != "assignment" {
            return None;
        }
        let first = self.node(id).first_child;
        if first == NONE {
            return None;
        }
        let second = self.node(first).next_sibling;
        if second == NONE {
            return None;
        }
        let third = self.node(second).next_sibling;
        if third == NONE || self.node(third).next_sibling != NONE {
            return None;
        }
        Some((first, second, third))
    }

    /// Both sides of an `=` or `=>` node.
    fn fortran_sides(&self, id: u32) -> Option<(u32, u32)> {
        self.fortran_sides_with_op(id).map(|(target, _, value)| (target, value))
    }

    /// The steps of a name with its subscripts and components, empty when the
    /// node is something else.
    fn fortran_parts(&self, id: u32) -> Vec<Part> {
        let mut parts = Vec::new();
        let mut at = id;
        loop {
            match self.kind(at) {
                "identifier" => {
                    parts.push(Part::Name(self.fortran_name(at), self.line(at)));
                    break;
                }
                "call" => {
                    let base = self.node(at).first_child;
                    if base == NONE {
                        return Vec::new();
                    }
                    let list = self.node(base).next_sibling;
                    if list == NONE || self.node(list).next_sibling != NONE {
                        return Vec::new();
                    }
                    parts.push(Part::Args(list));
                    at = base;
                }
                "member_access" => {
                    let base = self.node(at).first_child;
                    if base == NONE {
                        return Vec::new();
                    }
                    let pct = self.node(base).next_sibling;
                    if pct == NONE {
                        return Vec::new();
                    }
                    let name = self.node(pct).next_sibling;
                    if name == NONE || self.node(name).next_sibling != NONE {
                        return Vec::new();
                    }
                    parts.push(Part::Name(self.fortran_name(name), self.line(name)));
                    at = base;
                }
                _ => return Vec::new(),
            }
        }
        parts.reverse();
        parts
    }

    fn fortran_path(&self, parts: &[Part]) -> String {
        let mut out = String::new();
        for part in parts {
            if let Part::Name(name, _) = part {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(name);
            }
        }
        out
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
            let kind = self.kind(id);
            if matches!(kind, "identifier" | "call" | "member_access") {
                let parts = self.fortran_parts(id);
                if !parts.is_empty() {
                    self.fortran_reference(parts, reader, atoms);
                    continue;
                }
            }
            let first = self.node(id).first_child;
            if first == NONE {
                continue;
            }
            if kind.starts_with("paren") || kind.ends_with("_constructor") {
                // `[ REAL :: 1, 2 ]` is typed, and `( A( I ), I = 1, N )` runs
                // over its last items.
                let base = pending.len();
                let mut child = first;
                while child != NONE {
                    if self.kind(child) == "::" {
                        pending.truncate(base);
                    } else if self.fortran_sides(child).is_some() {
                        break;
                    } else {
                        pending.push(child);
                    }
                    child = self.node(child).next_sibling;
                }
                pending[base..].reverse();
            } else {
                let base = pending.len();
                let mut child = first;
                while child != NONE {
                    pending.push(child);
                    child = self.node(child).next_sibling;
                }
                pending[base..].reverse();
            }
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
        let mut child = self.node(list).first_child;
        while child != NONE {
            match self.kind(child) {
                "(" | ")" => {}
                "," => items.push(Vec::new()),
                _ => items.last_mut().expect("a list has a last item").push(child),
            }
            child = self.node(child).next_sibling;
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
        let first = self.node(id).first_child;
        if first == NONE {
            return;
        }
        let word = self.fortran_name(first);
        let mut items = Vec::new();
        let mut child = self.node(first).next_sibling;
        while child != NONE {
            if self.kind(child) != "," {
                items.push(child);
            }
            child = self.node(child).next_sibling;
        }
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
        let mut names = Vec::new();
        let mut has_only = false;
        let mut child = self.node(id).first_child;
        while child != NONE {
            match self.kind(child) {
                "identifier" | "use_rename" => names.push(child),
                "only" => has_only = true,
                _ => {}
            }
            child = self.node(child).next_sibling;
        }
        let Some(module) = names.first().map(|name| self.fortran_name(*name)) else { return };
        if !has_only {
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
