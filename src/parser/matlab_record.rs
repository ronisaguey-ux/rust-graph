//! What a MATLAB program records: one writer for both readers.
//!
//! `a (1)` calls `a` unless something in the function around it gives `a` a
//! value, and `a.b (1)` calls `b` unless `b` is a property or a field the file
//! stores into. A name alone is called where it is a statement (`hold on`) or a
//! function of the same file.
//!
//! The object of a method is `self`, whatever its first parameter is called: so
//! is what a constructor returns. `grow (obj, 1)` is `obj.grow (1)` if `grow` is
//! a method, as both are written. What a function hands on is what its outputs
//! hold at the end.

use super::d_tree::{Expr, Node, Routine, Try, Type};
use super::fortran::merged;
use super::r_record::{atom, quoted, Sink};
use std::collections::{BTreeMap, HashSet};

/// What the names of the file stand for, wherever it says so.
#[derive(Default)]
struct Names {
    functions: HashSet<String>,
    methods: HashSet<String>,
    /// The properties, and the fields that something is stored into.
    fields: HashSet<String>,
}

impl Names {
    fn learn(&mut self, expr: &Expr, class: bool) {
        match &expr.node {
            Node::Routine(routine) => {
                if let Some(name) = &routine.name {
                    let of = if class { &mut self.methods } else { &mut self.functions };
                    of.insert(name.clone());
                }
                return expr.node.each(&mut |inner| self.learn(inner, false));
            }
            Node::Type(of) => {
                each_member(of, |member| match &member.node {
                    Node::Declared(_, name) => drop(self.fields.insert(name.clone())),
                    Node::Assign(target, ..) => self.fields.extend(target_name(target).map(str::to_string)),
                    _ => {}
                });
                return expr.node.each(&mut |inner| self.learn(inner, true));
            }
            Node::Assign(target, ..) => self.store(target),
            _ => {}
        }
        let class = class && matches!(expr.node, Node::Body(_));
        expr.node.each(&mut |inner| self.learn(inner, class));
    }

    /// Each name after a dot in what is stored into.
    fn store(&mut self, target: &Expr) {
        match &target.node {
            Node::Merge(items) => items.iter().for_each(|item| self.store(item)),
            Node::Call(base, _) | Node::Index(base, _) => self.store(base),
            Node::Member(base, name, _) => {
                self.fields.insert(name.clone());
                self.store(base);
            }
            _ => {}
        }
    }
}

/// What the blocks of a class declare.
fn each_member<'a>(of: &'a Type, mut see: impl FnMut(&'a Expr)) {
    let blocks = of.body.iter().flat_map(|body| match &body.node {
        Node::Body(blocks) => blocks.as_slice(),
        _ => std::slice::from_ref(body),
    });
    for block in blocks {
        match &block.node {
            Node::Body(members) => members.iter().for_each(&mut see),
            _ => see(block),
        }
    }
}

fn target_name(target: &Expr) -> Option<&str> {
    match &target.node {
        Node::Declared(_, name) | Node::Name(name) => Some(name),
        _ => None,
    }
}

/// The names that what is stored into begins with: `a` for `a(1).b`.
fn roots(target: &Expr, names: &mut HashSet<String>) {
    match &target.node {
        Node::Merge(items) => items.iter().for_each(|item| roots(item, names)),
        Node::Call(base, _) | Node::Index(base, _) | Node::Member(base, ..) => roots(base, names),
        _ => names.extend(target_name(target).map(str::to_string)),
    }
}

/// The names that get a value in a function, without those of the functions in
/// it.
fn assigned(expr: &Expr, names: &mut HashSet<String>) {
    match &expr.node {
        Node::Routine(_) | Node::Type(_) => return,
        Node::Declared(_, name) => drop(names.insert(name.clone())),
        Node::Assign(target, ..) => roots(target, names),
        Node::Try(parts) => names.extend(parts.handlers.iter().filter_map(|(name, _)| name.clone())),
        _ => {}
    }
    expr.node.each(&mut |inner| assigned(inner, names));
}

fn declared(items: &[Expr]) -> Vec<String> {
    let mut names = Vec::new();
    items.iter().for_each(|item| item.names(&mut names));
    names
}
