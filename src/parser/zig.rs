//! Zig from tokens: what stands in a type or a block, and one expression parser
//! that needs no table of precedence, as a chain of operators is read for the
//! names on its sides.
//!
//! What the tree means is in `zig_record.rs`; `src/deep_facts/zig.rs` builds the
//! same tree off the CST.

use super::d_tree::{Expr, Node};
use super::fortran::MAX_DEPTH;
use super::zig_record::Writer;
use super::zig_tree::{
    array, aside, bound, call, captured, choice, contained, declared, entry, fallback, field, handed, listed, literal, made, name, opened, param,
    quoted, routine, stored, switched, tested, within, Arm, Loop, Signature,
};
use super::Parser;
use crate::lexer::zig_scan::{is_keyword, next, waits, Sort};

type Names<'a> = Vec<(&'a [u8], u32)>;

struct Token {
    sort: Sort,
    start: usize,
    end: usize,
    line: u32,
}

struct Reader<'a> {
    src: &'a [u8],
    toks: Vec<Token>,
    at: usize,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Parser<'_> {
    pub(super) fn run_zig(&mut self) {
        let (mut toks, mut line, mut start) = (Vec::new(), 1, 0);
        while start < self.src.len() {
            let (sort, end) = next(self.src, start);
            if !matches!(sort, Sort::Blank | Sort::Comment) {
                toks.push(Token { sort, start, end, line });
            }
            line += self.src[start..end].iter().filter(|byte| **byte == b'\n').count() as u32;
            start = end;
        }
        let mut reader = Reader { src: self.src, toks, at: 0, depth: 0, line: 1 };
        let mut items = Vec::new();
        while reader.at < reader.toks.len() {
            items.append(&mut reader.items(true));
            reader.at += 1;
        }
        self.facts.symbols[0].end_line = line;
        self.facts.lines = line;
        Writer::write(self, &Expr::body(items, 1, line));
    }
}

/// True for an operator that has a value on each side.
fn is_infix(op: &[u8]) -> bool {
    const INFIX: &[&[u8]] = &[
        b"!=", b"%", b"&", b"*", b"*%", b"**", b"*|", b"+", b"+%", b"++", b"+|", b"-", b"-%", b"-|", b"/", b"<", b"<<", b"<<|", b"<=",
        b"==", b">", b">=", b">>", b"^", b"and", b"or", b"|", b"||",
    ];
    INFIX.binary_search(&op).is_ok()
}

/// `=`, `+=`, `<<|=`
fn is_store(op: &[u8]) -> bool {
    op.ends_with(b"=") && !matches!(op, b"==" | b"!=" | b"<=" | b">=")
}

impl<'a> Reader<'a> {
    fn sort(&self) -> Option<Sort> {
        self.toks.get(self.at).map(|token| token.sort)
    }

    /// The operator, the bracket or the word that is `ahead` tokens on. A
    /// string is none of these.
    fn peek(&self, ahead: usize) -> &'a [u8] {
        match self.toks.get(self.at + ahead) {
            Some(token) if matches!(token.sort, Sort::Word | Sort::Sign) => &self.src[token.start..token.end],
            _ => b"",
        }
    }

    fn here(&self) -> u32 {
        self.toks.get(self.at).map_or(self.line, |token| token.line)
    }

    fn bump(&mut self) -> &'a [u8] {
        let Some(token) = self.toks.get(self.at) else { return b"" };
        let text = &self.src[token.start..token.end];
        self.line = token.line + text.iter().filter(|byte| **byte == b'\n').count() as u32;
        self.at += 1;
        text
    }

    fn accept(&mut self, text: &[u8]) -> bool {
        let found = self.peek(0) == text;
        if found {
            self.bump();
        }
        found
    }

    /// True for a word that can be a name, `ahead` tokens on.
    fn is_name(&self, ahead: usize) -> bool {
        self.toks.get(self.at + ahead).is_some_and(|token| token.sort == Sort::Word) && !is_keyword(self.peek(ahead))
    }

    /// True when a value may start with the next token.
    fn starts(&self) -> bool {
        match self.sort() {
            Some(Sort::Sign) => {
                matches!(self.peek(0), b"(" | b"[" | b"{" | b"." | b"@" | b"*" | b"**" | b"&" | b"?" | b"!" | b"-" | b"-%" | b"~")
            }
            Some(Sort::Word) => !matches!(
                self.peek(0),
                b"else" | b"orelse" | b"catch" | b"and" | b"or" | b"align" | b"callconv" | b"linksection" | b"addrspace"
            ),
            sort => matches!(sort, Some(Sort::Number | Sort::Text | Sort::Broken)),
        }
    }

    /// Reads one level further down, or skips a token when that is too deep.
    fn deeper(&mut self, read: impl FnOnce(&mut Self) -> Expr) -> Expr {
        if self.depth >= MAX_DEPTH {
            let line = self.here();
            self.bump();
            return Expr::nothing(line, line);
        }
        self.depth += 1;
        let found = read(self);
        self.depth -= 1;
        found
    }

    /// What a type or a block holds, up to its `}`, which is left standing.
    fn items(&mut self, member: bool) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.sort().is_some() && self.peek(0) != b"}" {
            let before = self.at;
            items.push(self.deeper(|reader| if member { reader.member() } else { reader.statement() }));
            if self.at == before {
                self.at += 1;
            }
        }
        items
    }

    /// `{ ... }`
    fn block(&mut self, member: bool) -> Expr {
        let line = self.here();
        if !self.accept(b"{") {
            return Expr::nothing(line, line);
        }
        let items = self.items(member);
        self.accept(b"}");
        Expr::body(items, line, self.line)
    }

    /// A function, a variable, a test or a `comptime` block.
    fn declaration(&mut self) -> Option<Expr> {
        let (start, mut shown) = (self.at, false);
        loop {
            match self.peek(0) {
                b"pub" | b"export" => shown = true,
                b"threadlocal" => {}
                b"extern" if !matches!(self.peek(1), b"struct" | b"union" | b"enum") => {}
                _ if self.at > start && self.sort() == Some(Sort::Text) => {}
                _ => break,
            }
            self.bump();
        }
        let line = self.here();
        let found = match self.peek(0) {
            b"inline" | b"noinline" if self.peek(1) == b"fn" => {
                self.bump();
                self.routine(shown, line)
            }
            b"fn" if self.is_name(1) => self.routine(shown, line),
            b"const" | b"var" => self.variable(shown, line),
            b"comptime" if matches!(self.peek(1), b"{" | b"const" | b"var") => {
                self.bump();
                match self.peek(0) {
                    b"{" => self.block(false),
                    _ => {
                        let line = self.here();
                        self.variable(shown, line)
                    }
                }
            }
            b"usingnamespace" => {
                self.bump();
                let value = self.expression();
                self.accept(b";");
                opened(value, line, self.line)
            }
            b"test" if matches!(self.toks.get(self.at + 1), Some(token) if token.sort != Sort::Sign) || self.peek(1) == b"{" => {
                self.bump();
                let from = self.toks.get(self.at).map_or(0, |token| token.start);
                let mut to = from;
                while self.sort().is_some() && self.peek(0) != b"{" {
                    to = self.toks[self.at].end;
                    self.bump();
                }
                let body = self.block(false);
                tested(&self.src[from..to], body, line, self.line)
            }
            _ => return None,
        };
        Some(found)
    }

    /// One thing in a type: a declaration, a field or an entry of an `enum`.
    fn member(&mut self) -> Expr {
        if let Some(found) = self.declaration() {
            return found;
        }
        self.accept(b"comptime");
        let line = self.here();
        let found = if self.is_name(0) && self.peek(1) == b":" {
            let name = self.bump();
            self.bump();
            let of = self.typed();
            self.clauses();
            let value = self.accept(b"=").then(|| self.expression());
            field(name, Some(of), value, line, self.line)
        } else if self.starts() {
            let of = self.expression();
            self.clauses();
            let value = self.accept(b"=").then(|| self.expression());
            entry(of, value, line)
        } else {
            self.bump();
            return Expr::nothing(line, line);
        };
        self.accept(b",");
        found
    }

    fn statement(&mut self) -> Expr {
        if let Some(found) = self.declaration() {
            return found;
        }
        let line = self.here();
        match self.peek(0) {
            b"defer" => {
                self.bump();
                self.deeper(Self::statement)
            }
            b"errdefer" => {
                self.bump();
                let binds = self.failed(line);
                let body = within(binds, self.deeper(Self::statement));
                Expr::new(Node::Branch(vec![(None, body)]), line, self.line)
            }
            b";" => {
                self.bump();
                Expr::nothing(line, line)
            }
            _ if self.starts() => {
                let mut items = Vec::new();
                loop {
                    items.push(self.stated());
                    if !self.accept(b",") {
                        break;
                    }
                    let _ = self.accept(b"const") || self.accept(b"var");
                }
                self.accept(b";");
                listed(items, line, self.line)
            }
            _ => {
                self.bump();
                Expr::nothing(line, line)
            }
        }
    }

    /// True for `if`, `while` and the others that a block may end.
    fn opens(&self) -> bool {
        matches!(self.peek(0), b"if" | b"while" | b"for" | b"switch" | b"inline" | b"{") || self.is_name(0) && self.peek(1) == b":"
    }

    /// `value`, `target = value`. A block ends the statement it stands in.
    fn stated(&mut self) -> Expr {
        let line = self.here();
        let opens = self.opens();
        let first = if opens { self.deeper(|reader| reader.atom(line)) } else { self.expression() };
        let closed = self.at.checked_sub(1).and_then(|last| self.toks.get(last)).is_some_and(|last| self.src[last.start] == b'}');
        // `switch (a) { ... }(b);` calls what it chose.
        if opens && closed && self.peek(0) != b"(" {
            return first;
        }
        let target = if opens {
            let first = self.behind(first, true);
            self.chain(first, true)
        } else {
            first
        };
        let op = self.peek(0);
        if !is_store(op) {
            return target;
        }
        self.bump();
        let value = self.deeper(Self::stated);
        match op {
            b"=" => stored(target, value, line, self.line),
            _ => Expr::assign(op, target, value),
        }
    }

    /// `align(a)`, `callconv(a)`
    fn clauses(&mut self) {
        while matches!(self.peek(0), b"align" | b"addrspace" | b"linksection" | b"callconv") {
            self.bump();
            self.list(b"(", b")");
        }
    }

    /// `const a: b = c;`, `const a, var b = c;`
    fn variable(&mut self, shown: bool, line: u32) -> Expr {
        self.bump();
        let mut targets = Vec::new();
        loop {
            let at = self.here();
            if self.is_name(0) && !matches!(self.peek(1), b"." | b".*" | b"[") {
                let name = self.bump();
                let of = self.accept(b":").then(|| self.typed());
                targets.push(declared(name, of, at));
            } else if self.starts() {
                targets.push(self.expression());
            }
            self.clauses();
            if !self.accept(b",") {
                break;
            }
            let _ = self.accept(b"const") || self.accept(b"var");
        }
        let value = self.accept(b"=").then(|| self.expression());
        self.accept(b";");
        bound(targets, value, shown, line, self.line)
    }

    /// `(comptime a: b, c, ...)`
    fn params(&mut self) -> Vec<Expr> {
        let mut params = Vec::new();
        if !self.accept(b"(") {
            return params;
        }
        while self.sort().is_some() && self.peek(0) != b")" {
            let line = self.here();
            if self.is_name(0) && self.peek(1) == b":" {
                let name = self.bump();
                self.bump();
                params.push(param(name, self.expression(), line));
            } else if !matches!(self.peek(0), b"comptime" | b"noalias") && self.starts() {
                params.push(self.expression());
            } else {
                self.bump();
            }
        }
        self.accept(b")");
        params
    }

    fn routine(&mut self, shown: bool, line: u32) -> Expr {
        self.bump();
        let name = self.bump();
        let params = self.params();
        self.clauses();
        let result = (self.peek(0) != b"{" && self.starts()).then(|| self.typed());
        let body = if self.accept(b";") { None } else { Some(self.block(false)) };
        routine(name, Signature { params, result }, body, shown, line, self.line)
    }

    /// The items between two brackets, whatever separates them.
    fn list(&mut self, open: &[u8], close: &[u8]) -> Vec<Expr> {
        let mut items = Vec::new();
        if !self.accept(open) {
            return items;
        }
        while self.sort().is_some() && self.peek(0) != close {
            if matches!(self.peek(0), b")" | b"]" | b"}") {
                break;
            }
            let line = self.here();
            if self.peek(0) == b"." && self.peek(2) == b"=" {
                self.bump();
                let name = self.bump();
                self.bump();
                let value = self.expression();
                items.push(Expr::pair(declared(name, None, line), value));
