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
    fn fortran_name(&self, id: u32) -> String {
        self.text_string(id).to_ascii_lowercase()
    }

    /// The first child that is an expression: a node, a name or a constant.
    fn fortran_operand(&self, id: u32) -> Option<u32> {
        self.children(id).into_iter().find(|child| {
            self.node(*child).first_child != NONE || matches!(self.kind(*child), "identifier" | "number" | "string")
        })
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
}
