//! Fortran, statement by statement.
//!
//! The lexer ends a statement where the next one starts, so this reader has a
//! whole statement in hand and decides by its first word. Fortran reserves no
//! word: a statement that assigns to a name is an assignment whatever the name
//! is. A declaration writes no event, only its initialisers do; what it
//! declares with bounds is an array, so `A( I, J )` names `a` and does not
//! call it.
//!
//! `src/deep_facts/fortran.rs` writes the same record off the CST.

use super::{Head, Kind, Parser, Token};
use crate::facts::{Call, Import, IMPORT_MODULE, IMPORT_STAR, KIND_FUNCTION};
use std::cell::Cell;
use std::collections::HashSet;

/// A block that is open, and what closes it.
enum Open {
    /// `IF`, `DO`, `WHERE`: a branch that joins at its `END`.
    Branch,
    /// `SELECT`, and whether one of its cases was read.
    Select(bool),
    /// `DO 10 ...`: joins after the statement labeled `10`.
    Labeled(String),
    /// `ASSOCIATE`, `BLOCK`: no branch.
    Plain,
}

#[derive(Default)]
struct Reader {
    open: Vec<Open>,
    /// The arrays declared so far, one set per open procedure.
    arrays: Vec<HashSet<String>>,
    /// Inside `INTERFACE` or a `TYPE` definition, which declare and run
    /// nothing: the word after the `END` that closes it.
    declaring: Option<&'static str>,
    /// How deep the brackets and one-line `IF`s being read are nested.
    depth: Cell<u32>,
}

/// Past this depth an expression names nothing: a nesting bomb costs a value,
/// not the stack.
pub(crate) const MAX_DEPTH: u32 = 200;

/// One value out of what an expression names: constants name nothing, and a
/// name written twice is one name.
pub(crate) fn merged(atoms: Vec<String>) -> String {
    let mut kept: Vec<String> = Vec::with_capacity(atoms.len());
    for atom in atoms {
        if !kept.contains(&atom) {
            kept.push(atom);
        }
    }
    match kept.len() {
        0 => "0".to_string(),
        1 => kept.remove(0),
        _ => format!("[\"m\",[{}]]", kept.join(",")),
    }
}

/// `["c",index,receiver,[arguments]]`; the receiver of `a%b( x )` is `a`.
pub(crate) fn call_value(index: usize, path: &str, args: &[String]) -> String {
    let receiver = path.rsplit_once('.').map_or("0".to_string(), |(owner, _)| format!("[\"n\",\"{owner}\"]"));
    format!("[\"c\",{index},{receiver},[{}]]", args.join(","))
}

impl<'a> Parser<'a> {
    /// The `=` or `=>` of an assignment: a name, its subscripts and components,
    /// and the mark.
    fn fortran_target(&self, toks: &[Token]) -> Option<usize> {
        let mut at = 0;
        loop {
            self.word_at(toks, at)?;
            at += 1;
            while toks.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                at = self.group_at(toks, at)?.1 + 1;
            }
            if !toks.get(at).is_some_and(|token| self.is_op(token, b"%")) {
                break;
            }
            at += 1;
        }
        toks.get(at).filter(|token| self.is_op(token, b"=") || self.is_op(token, b"=>")).map(|_| at)
    }

    /// The first parenthesised group of a statement.
    fn fortran_group(&self, stmt: &[Token]) -> Option<(usize, usize)> {
        stmt.iter().position(|token| self.is_op(token, b"(")).and_then(|open| self.group_at(stmt, open))
    }

    /// The parts of a list, split at the commas outside brackets.
    fn fortran_items<'t>(&self, toks: &'t [Token]) -> Vec<&'t [Token]> {
        let mut depth = 0i32;
        let items = toks.split(|token| {
            match self.raw(token) {
                b"(" | b"[" => depth += 1,
                b")" | b"]" => depth -= 1,
                _ => {}
            }
            depth == 0 && self.is_op(token, b",")
        });
        items.filter(|item| !item.is_empty()).collect()
    }

    fn fortran_position(&self, toks: &[Token], op: &[u8]) -> Option<usize> {
        let mut depth = 0i32;
        toks.iter().position(|token| {
            match self.raw(token) {
                b"(" | b"[" => depth += 1,
                b")" | b"]" => depth -= 1,
                _ => {}
            }
            depth == 0 && self.is_op(token, op)
        })
    }

    /// `X%Y( I )%Z` is `x.y.z`.
    fn fortran_path(&self, toks: &[Token]) -> String {
        let mut depth = 0i32;
        let mut path = String::new();
        for token in toks {
            match self.raw(token) {
                b"(" => depth += 1,
                b")" => depth -= 1,
                b"%" if depth == 0 => path.push('.'),
                _ if depth == 0 && token.kind == Kind::Ident => path.push_str(&self.text(token)),
                _ => {}
            }
        }
        path
    }

    fn fortran_value(&mut self, toks: &[Token], line: u32, reader: &Reader) {
        let value = self.fortran_merge(toks, reader);
        if value != "0" {
            self.event(&format!("[\"x\",{line},{value}]"));
        }
    }

    fn fortran_merge(&mut self, toks: &[Token], reader: &Reader) -> String {
        let mut atoms = Vec::new();
        self.fortran_atoms(toks, reader, &mut atoms);
        merged(atoms)
    }

    /// What an expression names, in order. Every operator combines its sides.
    fn fortran_atoms(&mut self, toks: &[Token], reader: &Reader, atoms: &mut Vec<String>) {
        if reader.depth.get() >= MAX_DEPTH {
            return;
        }
        reader.depth.set(reader.depth.get() + 1);
        self.fortran_operands(toks, reader, atoms);
        reader.depth.set(reader.depth.get() - 1);
    }

    fn fortran_operands(&mut self, toks: &[Token], reader: &Reader, atoms: &mut Vec<String>) {
        let mut at = 0;
        while at < toks.len() {
            if toks[at].kind == Kind::Ident {
                at = self.fortran_reference(toks, at, reader, atoms);
            } else if self.is_op(&toks[at], b"(") || self.is_op(&toks[at], b"[") {
                let Some((mut first, close)) = self.group_at(toks, at) else { return };
                // `[ REAL :: 1, 2 ]` is typed, and `( A( I ), I = 1, N )` runs over
                // its last items.
                if let Some(colon) = self.fortran_position(&toks[first..close], b"::") {
                    first += colon + 1;
                }
                for item in self.fortran_items(&toks[first..close]) {
                    if self.fortran_target(item).is_some() {
                        break;
                    }
                    self.fortran_atoms(item, reader, atoms);
                }
                at = close + 1;
            } else {
                at += 1;
            }
        }
    }

    /// The name at `at`, its subscripts and components: a path, or a call when
    /// its parentheses are neither an array's nor a substring's.
    fn fortran_reference(&mut self, toks: &[Token], at: usize, reader: &Reader, atoms: &mut Vec<String>) -> usize {
        let mut path = self.text(&toks[at]);
        let mut line = toks[at].line;
        let mut next = at + 1;
        let mut inner = Vec::new();
        loop {
            let group = toks.get(next).filter(|token| self.is_op(token, b"(")).and_then(|_| self.group_at(toks, next));
            if let Some((first, close)) = group {
                let args = &toks[first..close];
                let part = toks.get(close + 1).is_some_and(|token| self.is_op(token, b"%") || self.is_op(token, b"("));
                let array = part || reader.arrays.iter().any(|arrays| arrays.contains(&path));
                next = close + 1;
                if array || self.fortran_section(args) {
                    self.fortran_subscripts(args, reader, &mut inner);
                    continue;
                }
                let value = self.fortran_called(path, line, args, reader);
                atoms.push(value);
                atoms.append(&mut inner);
                return next;
            }
            match toks.get(next + 1).filter(|token| token.kind == Kind::Ident && self.is_op(&toks[next], b"%")) {
                Some(name) => {
                    path = format!("{path}.{}", self.text(name));
                    line = name.line;
                    next += 2;
                }
                None => break,
            }
        }
        atoms.push(format!("[\"n\",\"{path}\"]"));
        atoms.append(&mut inner);
        next
    }

    /// `( 1:N )`, `( ::2 )`: bounds are for arrays and strings, never for calls.
    fn fortran_section(&self, args: &[Token]) -> bool {
        self.fortran_position(args, b":").or_else(|| self.fortran_position(args, b"::")).is_some()
    }

    /// A subscript picks an element and is not the value read; the calls in it
    /// still run.
    fn fortran_subscripts(&mut self, toks: &[Token], reader: &Reader, atoms: &mut Vec<String>) {
        for item in self.fortran_items(toks) {
            let mut inner = Vec::new();
            self.fortran_atoms(item, reader, &mut inner);
            atoms.extend(inner.into_iter().filter(|atom| atom.starts_with("[\"c\"")));
        }
    }

    fn fortran_called(&mut self, path: String, line: u32, args: &[Token], reader: &Reader) -> String {
        let index = self.fortran_new_call(&path, line);
        let args = self.fortran_args(args, reader);
        call_value(index, &path, &args)
    }

    fn fortran_new_call(&mut self, path: &str, line: u32) -> usize {
        let symbol = self.top().symbol;
        let calls = &mut self.facts.symbols[symbol].calls;
        calls.push(Call { path: path.to_string(), line });
        calls.len() - 1
    }

    fn fortran_args(&mut self, toks: &[Token], reader: &Reader) -> Vec<String> {
        let mut args = Vec::new();
        for item in self.fortran_items(toks) {
            let named = item.len() > 1 && item[0].kind == Kind::Ident && self.is_op(&item[1], b"=");
            let value = self.fortran_merge(if named { &item[2..] } else { item }, reader);
            args.push(if named { format!("[\"k\",\"{}\",{value}]", self.text(&item[0])) } else { value });
        }
        args
    }
}
