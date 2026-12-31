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
    end_line: u32,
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
        let (mut toks, mut line, mut start) = (Vec::with_capacity(self.src.len() / 5), 1, 0);
        while start < self.src.len() {
            let (sort, end) = next(self.src, start);
            let start_line = line;
            if matches!(sort, Sort::Blank | Sort::Comment | Sort::Text | Sort::Broken) {
                line += self.src[start..end].iter().filter(|&&byte| byte == b'\n').count() as u32;
            }
            if !matches!(sort, Sort::Blank | Sort::Comment) {
                toks.push(Token { sort, start, end, line: start_line, end_line: line });
            }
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
#[inline]
fn is_infix(op: &[u8]) -> bool {
    matches!(
        op,
        b"!=" | b"%" | b"&" | b"*" | b"*%" | b"**" | b"*|" | b"+" | b"+%" | b"++" | b"+|" | b"-" | b"-%" | b"-|" | b"/" | b"<" | b"<<"
            | b"<<|" | b"<=" | b"==" | b">" | b">=" | b">>" | b"^" | b"and" | b"or" | b"|" | b"||"
    )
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

    #[inline]
    fn bump(&mut self) -> &'a [u8] {
        let Some(token) = self.toks.get(self.at) else { return b"" };
        let text = &self.src[token.start..token.end];
        self.line = token.end_line;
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

    fn is_field_name(&self, ahead: usize) -> bool {
        self.is_name(ahead) || matches!(self.peek(ahead), b"null" | b"true" | b"false" | b"undefined")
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
        let found = if self.is_field_name(0) && self.peek(1) == b":" {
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
            if self.is_field_name(0) && self.peek(1) == b":" {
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
            } else if self.starts() && !(self.peek(0) == b"*" && matches!(self.peek(1), b"]" | b":")) {
                items.push(self.expression());
            } else {
                self.bump();
            }
        }
        self.accept(close);
        items
    }

    fn expression(&mut self) -> Expr {
        self.deeper(|reader| {
            let first = reader.operand(true);
            reader.chain(first, true)
        })
    }

    /// The type of a name or of what a function results in: it ends before a
    /// `=` and before a `{`.
    fn typed(&mut self) -> Expr {
        self.deeper(|reader| {
            let first = reader.operand(false);
            reader.chain(first, false)
        })
    }

    /// `left` and the operators that follow it.
    fn chain(&mut self, mut left: Expr, makes: bool) -> Expr {
        loop {
            match self.peek(0) {
                b"orelse" => {
                    self.bump();
                    let right = self.deeper(|reader| reader.operand(makes));
                    left = fallback(left, right);
                }
                b"catch" => {
                    self.bump();
                    let line = self.here();
                    let binds = self.failed(line);
                    let right = self.deeper(|reader| reader.operand(makes));
                    left = fallback(left, within(binds, right));
                }
                b".." | b"..." => {
                    self.bump();
                    if self.starts() {
                        let right = self.deeper(|reader| reader.operand(makes));
                        left = Expr::infix(left, right);
                    }
                }
                op if is_infix(op) || op == b"!" => {
                    self.bump();
                    let right = self.deeper(|reader| reader.operand(makes));
                    left = Expr::infix(left, right);
                }
                _ => return left,
            }
        }
    }

    /// `|a, *b|`
    fn names(&mut self) -> Names<'a> {
        let mut names = Vec::new();
        if self.accept(b"|") {
            while self.sort().is_some() && !self.accept(b"|") {
                if self.is_name(0) {
                    names.push((self.peek(0), self.here()));
                }
                self.bump();
            }
        }
        names
    }

    /// The error that `|a|` names.
    fn failed(&mut self, line: u32) -> Option<Expr> {
        let names = self.names();
        (!names.is_empty()).then(|| captured(&names, vec![Expr::nothing(line, line)], line))
    }

    /// `(test)`, and what `|a|` after it stands for.
    fn head(&mut self) -> (Vec<Expr>, Names<'a>) {
        let items = self.list(b"(", b")");
        (items, self.names())
    }

    /// What an `if` or a loop does: a statement or a value.
    fn body(&mut self) -> Expr {
        match self.peek(0) {
            b"defer" | b"errdefer" => self.deeper(Self::statement),
            _ => self.deeper(Self::stated),
        }
    }

    /// `if (a) |b| c else if (d) e else f`. A chain may have any length.
    fn chosen(&mut self, line: u32, makes: bool) -> Expr {
        let mut arms = Vec::new();
        while self.accept(b"if") {
            let at = self.line;
            let (test, names) = self.head();
            let test = Expr::list(test, false, at, self.line);
            let test = if names.is_empty() { test } else { captured(&names, vec![test], at) };
            arms.push((Some(test), if makes { self.body() } else { self.typed() }));
            if self.peek(0) != b"else" || self.peek(1) != b"if" {
                if makes {
                    arms.extend(self.other().map(|other| (None, other)));
                } else if self.accept(b"else") {
                    self.names();
                    arms.push((None, self.typed()));
                }
                break;
            }
            self.bump();
        }
        choice(arms, line, self.line)
    }

    /// `else |a| b`
    fn other(&mut self) -> Option<Expr> {
        self.accept(b"else").then(|| {
            let line = self.line;
            let binds = self.failed(line);
            within(binds, self.body())
        })
    }

    /// A value with the signs before it, and the calls, the subscripts and the
    /// members behind it. `makes` is false where `T {` starts a body.
    fn operand(&mut self, makes: bool) -> Expr {
        let line = self.here();
        match self.peek(0) {
            b"*" | b"**" => {
                self.bump();
                self.pointed();
                self.prefixed(line, makes)
            }
            b"&" | b"?" | b"!" | b"-" | b"-%" | b"~" | b"try" | b"comptime" | b"nosuspend" | b"resume" | b"suspend" => {
                self.bump();
                self.prefixed(line, makes)
            }
            b"async" | b"await" if waits(self.peek(0), &self.src[self.toks[self.at].end..]) => {
                self.bump();
                self.prefixed(line, makes)
            }
            b"[" => {
                let sizes = self.list(b"[", b"]");
                self.pointed();
                let of = if self.starts() { self.deeper(|reader| reader.operand(false)) } else { Expr::nothing(line, line) };
                let found = array(of, sizes, line, self.line);
                self.behind(found, makes)
            }
            b"if" if !makes => self.chosen(line, false),
            _ => {
                let first = self.atom(line);
                self.behind(first, makes)
            }
        }
    }

    /// `const align(a)` behind the `*` or the `]` of a pointer.
    fn pointed(&mut self) {
        while matches!(self.peek(0), b"const" | b"volatile" | b"allowzero" | b"align" | b"addrspace") {
            if matches!(self.peek(0), b"align" | b"addrspace") {
                self.clauses();
            } else {
                self.bump();
            }
        }
    }

    fn prefixed(&mut self, line: u32, makes: bool) -> Expr {
        let inner = self.deeper(|reader| reader.operand(makes));
        Expr { line, ..inner }
    }

    /// `left(a)`, `left[a]`, `left{ a }`, `left.a`
    fn behind(&mut self, mut left: Expr, makes: bool) -> Expr {
        loop {
            left = match self.peek(0) {
                b"(" => {
                    let path = self.toks.get(self.at + 1).filter(|token| token.sort == Sort::Text);
                    let path = path.and_then(|token| quoted(&self.src[token.start..token.end]));
                    let args = self.list(b"(", b")");
                    call(left, args, path, self.line)
                }
                b"[" => {
                    let line = left.line;
                    let inner = self.list(b"[", b"]");
                    Expr::new(Node::Index(Box::new(left), inner), line, self.line)
                }
                b"{" if makes => {
                    let items = self.list(b"{", b"}");
                    made(left, items, self.line)
                }
                b".*" | b".?" => {
                    self.bump();
                    left
                }
                b"." if self.toks.get(self.at + 1).is_some_and(|token| token.sort == Sort::Word) => {
                    self.bump();
                    let at = self.here();
                    Expr::member(left, name_of(self.bump()), at)
                }
                _ => return left,
            }
        }
    }

    fn atom(&mut self, line: u32) -> Expr {
        let node = match self.peek(0) {
            b"(" => {
                let items = self.list(b"(", b")");
                return Expr::list(items, false, line, self.line);
            }
            b"{" => return self.block(false),
            b"." => {
                self.bump();
                match self.peek(0) {
                    b"{" => Node::Merge(self.list(b"{", b"}")),
                    _ => {
                        let at = self.here();
                        return literal(name_of(self.bump()), at);
                    }
                }
            }
            b"@" => {
                self.bump();
                let name = self.bump();
                Node::Name(format!("@{}", String::from_utf8_lossy(name)))
            }
            b"packed" | b"bitpack" | b"extern" | b"struct" | b"union" | b"opaque" | b"enum" => return self.contained(line),
            b"if" => return self.chosen(line, true),
            b"inline" | b"while" | b"for" => return self.turns(line),
            b"switch" => return self.switched(line),
            b"return" => {
                self.bump();
                Node::Return(self.starts().then(|| Box::new(self.expression())))
            }
            b"break" | b"continue" => {
                self.bump();
                if self.accept(b":") {
                    self.bump();
                }
                if self.starts() {
                    return handed(self.expression());
                }
                Node::Constant
            }
            b"error" => {
                self.bump();
                if self.accept(b".") {
                    self.bump();
                } else {
                    self.list(b"{", b"}");
                }
                Node::Constant
            }
            b"fn" => {
                self.bump();
                self.params();
                self.clauses();
                if self.starts() {
                    self.typed();
                }
                Node::Constant
            }
            b"asm" => return self.assembly(line),
            b"anyframe" => {
                self.bump();
                if self.accept(b"->") {
                    self.typed();
                }
                Node::Constant
            }
            // `blk: { ... }`
            _ if self.is_name(0) && self.peek(1) == b":" && matches!(self.peek(2), b"{" | b"inline" | b"while" | b"for" | b"switch") => {
                self.bump();
                self.bump();
                let line = self.here();
                return self.deeper(|reader| reader.atom(line));
            }
            _ if self.is_name(0) => name(self.bump()),
            _ => {
                self.bump();
                Node::Constant
            }
        };
        Expr::new(node, line, self.line)
    }

    /// `struct { ... }`, `union(enum) { ... }`
    fn contained(&mut self, line: u32) -> Expr {
        let _ = self.accept(b"packed") || self.accept(b"bitpack") || self.accept(b"extern");
        self.bump();
        let given = self.list(b"(", b")");
        if self.peek(0) != b"{" {
            return aside(given, line);
        }
        self.bump();
        let body = self.items(true);
        self.accept(b"}");
        contained(given, body, line, self.line)
    }

    /// `while (a) |b| : (c) d else e`, `for (a, 0..) |b, c| d else e`
    fn turns(&mut self, line: u32) -> Expr {
        self.accept(b"inline");
        let walks = self.peek(0) == b"for";
        if !walks && self.peek(0) != b"while" {
            return Expr::nothing(line, line);
        }
        self.bump();
        let (items, names) = self.head();
        let mut found = if walks {
            let first = if names.is_empty() { aside(items, line) } else { captured(&names, items, line) };
            Loop { first: Some(first), test: Expr::nothing(line, line), step: Vec::new(), body: Expr::nothing(line, line), other: None }
        } else {
            let test = Expr::list(items, false, line, self.line);
            let test = if names.is_empty() { test } else { captured(&names, vec![test], line) };
            Loop { first: None, test, step: Vec::new(), body: Expr::nothing(line, line), other: None }
        };
        if self.accept(b":") {
            self.accept(b"(");
            while self.sort().is_some() && !matches!(self.peek(0), b")" | b"}") {
                found.step.push(self.body());
                self.accept(b",");
            }
            self.accept(b")");
        }
        found.body = self.body();
        found.other = self.other();
        found.build(line, self.line)
    }

    /// `switch (a) { b, c...d => |e| f, else => g }`
    fn switched(&mut self, line: u32) -> Expr {
        self.bump();
        let of = self.list(b"(", b")");
        let of = Expr::list(of, false, line, self.line);
        let mut arms = Vec::new();
        if self.accept(b"{") {
            while self.sort().is_some() && self.peek(0) != b"}" {
                let (at, line) = (self.at, self.here());
                self.accept(b"inline");
                let mut values = Vec::new();
                while self.sort().is_some() && !matches!(self.peek(0), b"=>" | b"}" | b";") {
                    if self.starts() {
                        values.push(self.expression());
                    } else {
                        self.bump();
                    }
                }
                if self.accept(b"=>") {
                    let names = self.names();
                    let body = self.body();
                    arms.push(Arm { values, names, body, line });
                }
                self.accept(b",");
                if self.at == at {
                    self.bump();
                }
            }
            self.accept(b"}");
        }
        switched(of, arms, line, self.line)
    }

    /// `asm volatile ("..." : [a] "=r" (b), : [c] "r" (d) : "memory")`: what
    /// stands in the inner brackets is read, but for the type of a result.
    fn assembly(&mut self, line: u32) -> Expr {
        self.bump();
        self.accept(b"volatile");
        let (mut items, mut open) = (Vec::new(), 0);
        while self.sort().is_some() {
            if open > 0 && self.peek(0) == b"(" {
                let result = self.peek(1) == b"->";
                let inner = self.list(b"(", b")");
                items.extend(inner.into_iter().filter(|_| !result));
                continue;
            }
            match self.bump() {
                b"(" => open += 1,
                b")" => break,
                _ => {}
            }
        }
        Expr::new(Node::Merge(items), line, self.line)
    }
}

/// The name in `@"name"`.
fn name_of(word: &[u8]) -> &[u8] {
    word.strip_prefix(b"@\"").and_then(|word| word.strip_suffix(b"\"")).unwrap_or(word)
}
