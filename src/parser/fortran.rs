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

use super::{Frame, FrameKind, Head, Kind, Parser, Token};
use crate::facts::{Call, Import, IMPORT_MODULE, IMPORT_STAR, KIND_FUNCTION, KIND_MODULE};
use std::cell::Cell;
use std::collections::HashSet;
use std::fmt::Write as _;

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
    /// Whether an executable statement has been seen in each open unit.
    /// Statement functions are only valid before the first executable statement.
    executable: Vec<bool>,
    /// Inside `INTERFACE` or a `TYPE` definition, which declare and run
    /// nothing: the word after the `END` that closes it.
    declaring: Option<&'static str>,
    /// How deep the brackets and one-line `IF`s being read are nested.
    depth: Cell<u32>,
}

/// Past this depth an expression names nothing: a nesting bomb costs a value,
/// not the stack.
pub(crate) const MAX_DEPTH: u32 = 200;

/// The first words of the statements that write no event.
const SILENT: &[&str] = &[
    "abstract", "asynchronous", "backspace", "block", "blockdata", "common", "contains", "contiguous", "continue", "cycle",
    "data", "dimension", "endfile", "enum", "enumerator", "equivalence", "error", "exit", "external", "final",
    "format", "generic", "go",
    "goto", "implicit", "intent", "intrinsic", "module", "namelist", "optional", "pointer", "private", "procedure",
    "program", "protected", "public", "return", "rewind", "save", "sequence", "stop", "target", "value", "volatile",
    "allocatable",
];

const TYPES: &[&str] = &[
    "integer", "real", "double", "doubleprecision", "character", "logical", "complex", "type", "class", "procedure",
];

/// One value out of what an expression names: constants name nothing, and a
/// name written twice is one name.
pub(crate) fn merged(mut atoms: Vec<String>) -> String {
    match atoms.len() {
        0 => "0".to_string(),
        1 => atoms.swap_remove(0),
        2..=6 => {
            let mut kept: Vec<&str> = Vec::with_capacity(atoms.len());
            for atom in &atoms {
                let s = atom.as_str();
                if !kept.contains(&s) {
                    kept.push(s);
                }
            }
            if kept.len() == 1 {
                atoms.swap_remove(0)
            } else {
                let cap = 7 + kept.iter().map(|s| s.len() + 1).sum::<usize>();
                let mut out = String::with_capacity(cap);
                out.push_str("[\"m\",[");
                for (i, s) in kept.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(s);
                }
                out.push_str("]]");
                out
            }
        }
        _ => {
            let mut seen = HashSet::with_capacity(atoms.len());
            let mut kept: Vec<&str> = Vec::with_capacity(atoms.len());
            for atom in &atoms {
                let s = atom.as_str();
                if seen.insert(s) {
                    kept.push(s);
                }
            }
            if kept.len() == 1 {
                atoms.swap_remove(0)
            } else {
                let cap = 7 + kept.iter().map(|s| s.len() + 1).sum::<usize>();
                let mut out = String::with_capacity(cap);
                out.push_str("[\"m\",[");
                for (i, s) in kept.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(s);
                }
                out.push_str("]]");
                out
            }
        }
    }
}

/// `["c",index,receiver,[arguments]]`; the receiver of `a%b( x )` is `a`.
pub(crate) fn call_value(index: usize, path: &str, args: &[String]) -> String {
    let args_len: usize = args.iter().map(|a| a.len() + 1).sum();
    let owner = path.rsplit_once('.').map(|(o, _)| o);
    let mut out = String::with_capacity(18 + owner.map_or(1, |o| o.len() + 8) + args_len);
    out.push_str("[\"c\",");
    let _ = write!(out, "{index},");
    match owner {
        Some(o) => {
            out.push_str("[\"n\",\"");
            out.push_str(o);
            out.push_str("\"],[");
        }
        None => out.push_str("0,["),
    }
    for (i, arg) in args.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(arg);
    }
    out.push_str("]]");
    out
}

impl<'a> Parser<'a> {
    pub(super) fn run_fortran(&mut self) {
        let mut reader = Reader {
            arrays: vec![HashSet::new()],
            executable: vec![false],
            ..Reader::default()
        };
        let mut stmt: Vec<Token> = Vec::new();
        loop {
            let token = self.next_token();
            let end = token.kind == Kind::Eof;
            if end || token.kind == Kind::Newline || self.is_op(&token, b";") {
                if let Some(last) = stmt.last() {
                    self.last_line = last.line;
                }
                self.labeled_statement(&stmt, &mut reader);
                stmt.clear();
                if end {
                    self.last_line = token.line;
                    while self.frames.len() > 1 {
                        self.pop_frame();
                    }
                    return;
                }
            } else {
                stmt.push(token);
            }
        }
    }

    fn labeled_statement(&mut self, stmt: &[Token], reader: &mut Reader) {
        let label = stmt.first().filter(|token| token.kind == Kind::Num).map(|token| self.text(token));
        let mut rest = &stmt[usize::from(label.is_some())..];
        // `OUTER: DO I = 1, N`: the name of a construct.
        if rest.len() > 2 && rest[0].kind == Kind::Ident && self.is_op(&rest[1], b":") {
            rest = &rest[2..];
        }
        if !rest.is_empty() {
            self.fortran_statement(rest, reader);
        }
        while let (Some(label), Some(Open::Labeled(open))) = (&label, reader.open.last()) {
            if open != label {
                break;
            }
            reader.open.pop();
            self.event("[\"j\"]");
        }
    }

    fn fortran_mark_executable(reader: &mut Reader) {
        if let Some(flag) = reader.executable.last_mut() {
            *flag = true;
        }
    }

    fn fortran_statement(&mut self, stmt: &[Token], reader: &mut Reader) {
        let Some(word) = self.word_at(stmt, 0) else { return };
        let line = stmt[0].line;
        if let Some(what) = reader.declaring {
            if word.strip_prefix("end") == Some(what) || word == "end" && self.word_at(stmt, 1).as_deref() == Some(what) {
                reader.declaring = None;
            }
            return;
        }
        if let Some(equal) = self.fortran_target(stmt) {
            let in_exec = reader.executable.last().copied().unwrap_or(false);
            if !in_exec
                && self.is_op(&stmt[equal], b"=")
                && self.fortran_statement_function(&stmt[..equal], &stmt[equal + 1..], line, reader)
            {
                return;
            }
            Self::fortran_mark_executable(reader);
            return self.fortran_assignment(&stmt[..equal], &stmt[equal + 1..], line, reader);
        }
        if let Some(head) = self.fortran_head(stmt) {
            reader.open.clear();
            reader.arrays.push(HashSet::new());
            reader.executable.push(false);
            self.last_line = line;
            self.push_function(head, stmt[0].col, None);
            return;
        }
        let paren = self.fortran_group(stmt).filter(|(first, _)| *first == 2);
        match word.as_str() {
            "if" | "where" | "forall" => {
                Self::fortran_mark_executable(reader);
                let Some((first, close)) = paren else { return };
                self.fortran_value(&stmt[first..close], line, reader);
                let body = &stmt[close + 1..];
                let then = body.len() == 1 && self.word_at(body, 0).as_deref() == Some("then");
                // The three labels of an arithmetic `IF` branch away.
                if body.first().is_some_and(|token| token.kind == Kind::Num) {
                    return;
                }
                self.event("[\"b\"]");
                if then || body.is_empty() {
                    reader.open.push(Open::Branch);
                } else {
                    if reader.depth.get() < MAX_DEPTH {
                        reader.depth.set(reader.depth.get() + 1);
                        self.fortran_statement(body, reader);
                        reader.depth.set(reader.depth.get() - 1);
                    }
                    self.event("[\"j\"]");
                }
            }
            "else" | "elseif" | "elsewhere" => {
                self.event("[\"e\"]");
                match self.fortran_group(stmt) {
                    Some((first, close)) => self.fortran_value(&stmt[first..close], line, reader),
                    None => self.event("[\"f\"]"),
                }
            }
            "do" => {
                Self::fortran_mark_executable(reader);
                self.fortran_loop(&stmt[1..], line, reader);
            }
            "select" | "selectcase" => {
                Self::fortran_mark_executable(reader);
                if let Some((first, close)) = self.fortran_group(stmt) {
                    self.fortran_value(&stmt[first..close], line, reader);
                }
                reader.open.push(Open::Select(false));
            }
            _ if self.fortran_case(stmt, &word) => {
                if let Some(Open::Select(seen)) = reader.open.last_mut() {
                    let mark = if std::mem::replace(seen, true) { "[\"e\"]" } else { "[\"b\"]" };
                    self.event(mark);
                    if self.word_at(stmt, 1).as_deref() == Some("default") {
                        self.event("[\"f\"]");
                    }
                }
            }
            "parameter" | "associate" => {
                let (first, close) = paren.unwrap_or((stmt.len(), stmt.len()));
                if word == "associate" {
                    Self::fortran_mark_executable(reader);
                    reader.open.push(Open::Plain);
                }
                self.fortran_bindings(&stmt[first..close], line, reader);
            }
            "block" if stmt.len() == 1 => {
                Self::fortran_mark_executable(reader);
                reader.open.push(Open::Plain);
            }
            "interface" => reader.declaring = Some("interface"),
            "abstract" if self.word_at(stmt, 1).as_deref() == Some("interface") => reader.declaring = Some("interface"),
            "type" if paren.is_none() => reader.declaring = Some("type"),
            "call" => {
                Self::fortran_mark_executable(reader);
                self.fortran_call(&stmt[1..], line, reader);
            }
            "read" | "write" | "print" => {
                Self::fortran_mark_executable(reader);
                self.fortran_transfer(stmt, &word, line, reader);
            }
            "use" => self.fortran_use(&stmt[1..], line),
            "include" => {
                if let Some(file) = stmt.get(1).filter(|token| token.kind == Kind::Str) {
                    let module = self.string_value(file);
                    self.facts.imports.push(Import { line, module, kind: IMPORT_STAR, ..Import::default() });
                }
            }
            "module" | "program"
                if self.word_at(stmt, 1).is_some_and(|next| {
                    word == "program" || !matches!(next.as_str(), "procedure" | "subroutine" | "function")
                }) =>
            {
                if let Some(name) = self.word_at(stmt, 1) {
                    let index = self.add_symbol(name, String::new(), KIND_MODULE, line, Vec::new());
                    reader.open.clear();
                    reader.arrays.push(HashSet::new());
                    reader.executable.push(false);
                    self.last_line = line;
                    self.frames.push(Frame {
                        kind: FrameKind::Module,
                        symbol: index,
                        class: String::new(),
                        receiver: String::new(),
                        col: stmt[0].col,
                        saved: None,
                        defines: Some(index),
                        type_only: false,
                        initialiser: false,
                        enumerators: false,
                    });
                }
            }
            "entry" => {
                if let Some(name) = self.word_at(stmt, 1) {
                    let params = self.fortran_params(&stmt[2..]);
                    self.add_symbol(name, String::new(), KIND_FUNCTION, line, params);
                }
            }
            _ if word.starts_with("end") && self.fortran_end(stmt, &word, reader) => {}
            _ if TYPES.contains(&word.as_str()) => self.fortran_declaration(stmt, line, reader),
            _ if SILENT.contains(&word.as_str()) => {
                if matches!(
                    word.as_str(),
                    "backspace" | "continue" | "cycle" | "endfile" | "error" | "exit" | "go" | "goto" | "return" | "rewind" | "stop"
                ) {
                    Self::fortran_mark_executable(reader);
                } else if matches!(word.as_str(), "dimension" | "common" | "allocatable" | "pointer" | "target") {
                    self.fortran_bounds(&stmt[1..], paren.is_some(), reader);
                }
            }
            _ => {
                Self::fortran_mark_executable(reader);
                self.fortran_value(stmt, line, reader);
            }
        }
    }

    /// `CABS1( ZDUM ) = ABS( REAL( ZDUM ) ) + ABS( AIMAG( ZDUM ) )`: a
    /// statement function in the specification part of a program unit.
    fn fortran_statement_function(&mut self, target: &[Token], value: &[Token], line: u32, reader: &Reader) -> bool {
        if target.len() < 3 || target[0].kind != Kind::Ident || !self.is_op(&target[1], b"(") {
            return false;
        }
        let Some((first, close)) = self.group_at(target, 1) else { return false };
        if close + 1 != target.len() {
            return false;
        }
        let name = self.text(&target[0]);
        if reader.arrays.iter().any(|arrays| arrays.contains(&name)) {
            return false;
        }
        let mut params = Vec::new();
        for item in self.fortran_items(&target[first..close]) {
            if item.len() != 1 || item[0].kind != Kind::Ident {
                return false;
            }
            params.push(self.text(&item[0]));
        }
        let end_line = self.last_line;
        let index = self.add_symbol(name, String::new(), KIND_FUNCTION, line, params);
        self.frames.push(Frame {
            kind: FrameKind::Function,
            symbol: index,
            class: String::new(),
            receiver: String::new(),
            col: target[0].col,
            saved: None,
            defines: Some(index),
            type_only: false,
            initialiser: false,
            enumerators: false,
        });
        let rhs = self.fortran_merge(value, reader);
        self.event(&format!("[\"r\",{line},{rhs}]"));
        self.last_line = end_line;
        self.pop_frame();
        true
    }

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

    /// `[PURE] [type] SUBROUTINE|FUNCTION name (parameters)`.
    fn fortran_head(&self, stmt: &[Token]) -> Option<Head> {
        let mut at = 0;
        loop {
            match self.word_at(stmt, at)?.as_str() {
                "subroutine" | "function" => break,
                "pure" | "impure" | "elemental" | "recursive" | "module" | "precision" => at += 1,
                word if TYPES.contains(&word) => {
                    at += 1;
                    if stmt.get(at).is_some_and(|token| self.is_op(token, b"*")) {
                        at += 1;
                        at += usize::from(stmt.get(at).is_some_and(|token| token.kind == Kind::Num));
                    }
                    if stmt.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                        at = self.group_at(stmt, at)?.1 + 1;
                    }
                }
                _ => return None,
            }
        }
        let name = self.word_at(stmt, at + 1)?;
        Some(Head { name, params: self.fortran_params(&stmt[at + 2..]), ..Head::default() })
    }

    fn fortran_params(&self, toks: &[Token]) -> Vec<String> {
        let group = toks.first().filter(|token| self.is_op(token, b"(")).and_then(|_| self.group_at(toks, 0));
        let Some((first, close)) = group else { return Vec::new() };
        toks[first..close].iter().filter(|token| token.kind == Kind::Ident).map(|token| self.text(token)).collect()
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

    /// `ONE = 1.0, TWO = 2.0`: each item binds its name.
    fn fortran_bindings(&mut self, toks: &[Token], line: u32, reader: &Reader) {
        for item in self.fortran_items(toks) {
            if let Some(equal) = self.fortran_target(item) {
                self.fortran_assignment(&item[..equal], &item[equal + 1..], line, reader);
            }
        }
    }

    /// `REAL( WP ), DIMENSION( N ) :: A, B = 1`: bounds make an array and an
    /// initialiser is an assignment.
    fn fortran_declaration(&mut self, stmt: &[Token], line: u32, reader: &mut Reader) {
        let (all, names) = match self.fortran_position(stmt, b"::") {
            Some(colon) => {
                let bounds = (0..colon).any(|at| self.word_at(stmt, at).as_deref() == Some("dimension"));
                (bounds, &stmt[colon + 1..])
            }
            None => {
                let double = self.word_at(stmt, 0).as_deref() == Some("double");
                let mut at = if double { 2 } else { 1 };
                if stmt.get(at).is_some_and(|token| self.is_op(token, b"*")) {
                    at += 1 + usize::from(stmt.get(at + 1).is_some_and(|token| token.kind == Kind::Num));
                }
                if stmt.get(at).is_some_and(|token| self.is_op(token, b"(")) {
                    at = self.group_at(stmt, at).map_or(stmt.len(), |(_, close)| close + 1);
                }
                (false, &stmt[at..])
            }
        };
        self.fortran_bounds(names, all, reader);
        self.fortran_bindings(names, line, reader);
    }

    /// The names a declaration gives bounds: `A( N )`, or every one when the
    /// bounds are an attribute.
    fn fortran_bounds(&self, toks: &[Token], all: bool, reader: &mut Reader) {
        let mut depth = 0i32;
        let mut value = false;
        for (index, token) in toks.iter().enumerate() {
            match self.raw(token) {
                b"(" | b"[" => depth += 1,
                b")" | b"]" => depth -= 1,
                b"," if depth == 0 => value = false,
                b"=" | b"=>" => value = true,
                _ if depth == 0 && !value && token.kind == Kind::Ident => {
                    let bounds = all || toks.get(index + 1).is_some_and(|next| self.is_op(next, b"("));
                    if let Some(arrays) = reader.arrays.last_mut().filter(|_| bounds) {
                        arrays.insert(self.text(token));
                    }
                }
                _ => {}
            }
        }
    }

    /// `DO [10[,]] I = 1, N[, K]`, `DO WHILE ( A )`, `DO CONCURRENT ( ... )`, `DO`.
    fn fortran_loop(&mut self, header: &[Token], line: u32, reader: &mut Reader) {
        let label = header.first().filter(|token| token.kind == Kind::Num).map(|token| self.text(token));
        let mut at = usize::from(label.is_some());
        at += usize::from(header.get(at).is_some_and(|token| self.is_op(token, b",")));
        let header = &header[at..];
        match self.fortran_target(header) {
            Some(equal) => {
                self.event("[\"b\"]");
                let bounds: Vec<String> =
                    self.fortran_items(&header[equal + 1..]).into_iter().map(|item| self.fortran_merge(item, reader)).collect();
                let name = self.fortran_path(&header[..equal]);
                self.event(&format!("[\"a\",{line},[\"{name}\"],[\"t\",[{}]],0]", bounds.join(",")));
            }
            None => {
                if let Some((first, close)) = self.fortran_group(header) {
                    self.fortran_value(&header[first..close], line, reader);
                }
                self.event("[\"b\"]");
            }
        }
        reader.open.push(label.map_or(Open::Branch, Open::Labeled));
    }

    /// `CASE ( 1 )`, `TYPE IS ( REAL )`, `CLASS DEFAULT`.
    fn fortran_case(&self, stmt: &[Token], word: &str) -> bool {
        word == "case" || matches!(word, "type" | "class") && matches!(self.word_at(stmt, 1).as_deref(), Some("is" | "default"))
    }

    /// `END`, `END IF`, `ENDDO`: true when the statement ends something.
    fn fortran_end(&mut self, stmt: &[Token], word: &str, reader: &mut Reader) -> bool {
        let second = self.word_at(stmt, 1).unwrap_or_default();
        let what = if word == "end" { second.as_str() } else { &word[3..] };
        match what {
            "" | "subroutine" | "function" | "procedure" | "program" | "module" => {
                if self.frames.len() > 1 {
                    reader.open.clear();
                    reader.arrays.pop();
                    reader.executable.pop();
                    self.pop_frame();
                }
            }
            // A labeled loop joins at its label, whatever stands there.
            "do" if matches!(reader.open.last(), Some(Open::Labeled(_))) => {}
            "if" | "do" | "select" | "where" | "forall" | "associate" | "block" => {
                while let Some(open) = reader.open.pop() {
                    if !matches!(open, Open::Plain) {
                        self.event("[\"j\"]");
                    }
                    if !matches!(open, Open::Labeled(_)) {
                        break;
                    }
                }
            }
            "submodule" | "blockdata" | "enum" => {}
            _ => return false,
        }
        true
    }

    fn fortran_assignment(&mut self, target: &[Token], value: &[Token], line: u32, reader: &Reader) {
        // `A( F( I ) ) = 0` calls `f` before it stores.
        let mut calls = Vec::new();
        let mut at = 0;
        while at < target.len() {
            let group = if self.is_op(&target[at], b"(") { self.group_at(target, at) } else { None };
            if let Some((first, close)) = group {
                self.fortran_subscripts(&target[first..close], reader, &mut calls);
                at = close;
            }
            at += 1;
        }
        let calls = merged(calls);
        if calls != "0" {
            self.event(&format!("[\"x\",{line},{calls}]"));
        }
        let name = self.fortran_path(target);
        let value = self.fortran_merge(value, reader);
        let weak = u8::from(target.last().is_some_and(|token| self.is_op(token, b")")));
        self.event(&format!("[\"a\",{line},[\"{name}\"],{value},{weak}]"));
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
                    path.push('.');
                    path.push_str(&self.text(name));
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

    /// `CALL A%B( X )`.
    fn fortran_call(&mut self, toks: &[Token], line: u32, reader: &Reader) {
        let Some(first) = toks.first() else { return };
        let line_of_name = first.line;
        let open = (0..toks.len())
            .find(|at| self.is_op(&toks[*at], b"(") && self.group_at(toks, *at).is_some_and(|(_, close)| close + 1 == toks.len()))
            .unwrap_or(toks.len());
        let path = self.fortran_path(&toks[..open]);
        let args = if open < toks.len() { &toks[open + 1..toks.len() - 1] } else { &[] };
        let value = self.fortran_called(path, line_of_name, args, reader);
        self.event(&format!("[\"x\",{line},{value}]"));
    }

    /// `WRITE( 6, * ) A` passes what it writes; `READ( 5, * ) A` assigns it.
    fn fortran_transfer(&mut self, stmt: &[Token], word: &str, line: u32, reader: &Reader) {
        let mut rest = &stmt[1..];
        let mut control: &[Token] = &[];
        if word != "print" && rest.first().is_some_and(|token| self.is_op(token, b"(")) {
            let Some((first, close)) = self.group_at(rest, 0) else { return };
            control = &rest[first..close];
            rest = &rest[close + 1..];
        }
        let mut items = self.fortran_items(rest);
        if control.is_empty() && !items.is_empty() {
            control = items.remove(0);
        }
        let index = self.fortran_new_call(word, stmt[0].line);
        let mut args = self.fortran_args(control, reader);
        let mut targets = Vec::new();
        for item in items {
            if word != "read" {
                args.push(self.fortran_merge(item, reader));
                continue;
            }
            let mut names = Vec::new();
            self.fortran_atoms(item, reader, &mut names);
            targets.extend(names.iter().filter_map(|atom| atom.strip_prefix("[\"n\",")?.strip_suffix(']').map(str::to_string)));
        }
        let value = call_value(index, word, &args);
        if targets.is_empty() {
            self.event(&format!("[\"x\",{line},{value}]"));
        } else {
            self.event(&format!("[\"a\",{line},[{}],{value},1]", targets.join(",")));
        }
    }

    /// `USE [, INTRINSIC ::] M [, ONLY: A, B => C]`.
    fn fortran_use(&mut self, toks: &[Token], line: u32) {
        let toks = &toks[self.fortran_position(toks, b"::").map_or(0, |colon| colon + 1)..];
        let Some(module) = self.word_at(toks, 0) else { return };
        let only = self.word_at(toks, 2).as_deref() == Some("only") && toks.get(3).is_some_and(|token| self.is_op(token, b":"));
        if !only {
            let alias = module.clone();
            self.facts.imports.push(Import { line, module: module.clone(), alias, kind: IMPORT_MODULE, ..Import::default() });
        }
        for item in self.fortran_items(&toks[(if only { 4 } else { 1 }).min(toks.len())..]) {
            let Some(alias) = self.word_at(item, 0) else { continue };
            let name = if item.len() == 3 { self.word_at(item, 2) } else { (item.len() == 1).then(|| alias.clone()) };
            if let Some(name) = name {
                self.facts.imports.push(Import { line, module: module.clone(), name, alias, kind: IMPORT_MODULE });
            }
        }
    }
}
