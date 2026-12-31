//! R from tokens: one expression parser over the precedence table of R's own
//! `gram.y`.
//!
//! A newline ends an expression in a block and at the top of the file, and is
//! nothing inside `(` and `[`. What the tree means is in `r_record.rs`;
//! `src/deep_facts/r.rs` builds the same tree off the CST.

use super::fortran::MAX_DEPTH;
use super::r_record::{unquote, Arg, Expr, Function, Node, Sink, Writer};
use super::{Frame, FrameKind, Kind, Parser, Token};
use crate::facts::{Facts, KIND_CLASS, KIND_FUNCTION};
use crate::lexer::r_tokens::constant;

/// How tightly an operator holds its sides, and whether it groups to the right.
fn infix(op: &[u8]) -> Option<(u8, bool)> {
    Some(match op {
        b"?" => (1, false),
        b"=" => (3, true),
        b"<-" | b"<<-" => (4, true),
        b":=" => (5, true),
        b"->" | b"->>" => (6, false),
        b"~" => (7, false),
        b"||" | b"|" => (9, false),
        b"&&" | b"&" => (10, false),
        b"==" | b"!=" | b"<" | b">" | b"<=" | b">=" => (12, false),
        b"+" | b"-" => (13, false),
        b"*" | b"/" => (14, false),
        b"|>" | [b'%', ..] => (15, false),
        b"=>" => (16, false),
        b":" => (17, false),
        b"^" | b"**" => (19, true),
        _ => return None,
    })
}

fn prefix(op: &[u8]) -> Option<u8> {
    Some(match op {
        b"?" => 2,
        b"~" => 8,
        b"!" => 11,
        b"-" | b"+" => 18,
        _ => return None,
    })
}

struct Reader<'r, 'a> {
    src: &'a [u8],
    toks: &'r [Token],
    at: usize,
    /// Inside `(` or `[`, where a newline ends nothing.
    group: bool,
    /// How many braces are open.
    blocks: u32,
    depth: u32,
    /// The last line read.
    line: u32,
}

impl Sink for Parser<'_> {
    fn facts(&mut self) -> &mut Facts {
        &mut self.facts
    }

    fn event(&mut self, text: &str) {
        Parser::event(self, text);
    }

    fn call(&mut self, path: String, line: u32) -> usize {
        let symbol = self.top().symbol;
        let calls = &mut self.facts.symbols[symbol].calls;
        calls.push(crate::facts::Call { path, line });
        calls.len() - 1
    }

    fn open_in(&mut self, name: String, owner: String, params: Vec<String>, line: u32) {
        let symbol = self.add_symbol(name, owner, KIND_FUNCTION, line, params);
        self.record_frame(FrameKind::Function, symbol, String::new(), symbol);
    }

    fn contain_in(&mut self, name: String, owner: String, bases: Vec<String>, line: u32) {
        let around = self.top().symbol;
        let symbol = self.add_symbol(name.clone(), owner, KIND_CLASS, line, Vec::new());
        self.facts.symbols[symbol].bases = bases;
        self.record_frame(FrameKind::Class, around, name, symbol);
    }

    fn owner(&self) -> String {
        self.frames.last().map_or_else(String::new, |frame| frame.class.clone())
    }

    fn close(&mut self, end: u32) {
        self.last_line = end;
        self.pop_frame();
    }
}

impl Parser<'_> {
    /// A frame that writes onto `symbol` and defines `defines`.
    fn record_frame(&mut self, kind: FrameKind, symbol: usize, class: String, defines: usize) {
        self.frames.push(Frame {
            kind,
            symbol,
            class,
            receiver: String::new(),
            col: 0,
            saved: None,
            defines: Some(defines),
            type_only: false,
            initialiser: false,
            enumerators: false,
        });
    }

    pub(super) fn run_r(&mut self) {
        let mut toks = Vec::with_capacity((self.src.len() / 4).max(16));
        loop {
            let token = self.next_token();
            if token.kind == Kind::Eof {
                break;
            }
            toks.push(token);
        }
        let mut reader = Reader { src: self.src, toks: &toks, at: 0, group: false, blocks: 0, depth: 0, line: 1 };
        let mut buf = String::new();
        let mut writer = Writer::new(self, &mut buf);
        // One statement at a time, so a file is never held as a tree.
        while let Some(statement) = reader.statement() {
            writer.statement(&statement);
        }
    }
}

impl<'a> Reader<'_, 'a> {
    #[inline]
    fn raw(&self, at: usize) -> &'a [u8] {
        self.toks.get(at).map_or(b"", |token| &self.src[token.start as usize..token.end as usize])
    }

    #[inline]
    fn kind(&self) -> Kind {
        self.toks.get(self.at).map_or(Kind::Eof, |token| token.kind)
    }

    #[inline]
    fn newlines(&mut self) {
        while self.kind() == Kind::Newline {
            self.at += 1;
        }
    }

    /// The text of the next token: empty where nothing more can be read.
    #[inline]
    fn peek(&mut self) -> &'a [u8] {
        if self.group {
            self.newlines();
        }
        self.raw(self.at)
    }

    #[inline]
    fn bump(&mut self) -> &'a [u8] {
        let text = self.raw(self.at);
        if let Some(token) = self.toks.get(self.at) {
            let extra = match token.kind {
                Kind::Newline => 1,
                Kind::Str | Kind::Ident => text.iter().filter(|byte| **byte == b'\n').count() as u32,
                _ => 0,
            };
            self.line = token.line + extra;
            self.at += 1;
        }
        text
    }

    /// The next statement of the file or of the block around it, whose brace
    /// is left standing.
    fn statement(&mut self) -> Option<Expr> {
        loop {
            match (self.kind(), self.peek()) {
                (Kind::Eof, _) => return None,
                (Kind::Op, b"}") if self.blocks > 0 => return None,
                (Kind::Newline, _) | (Kind::Op, b";" | b"," | b")" | b"]" | b"}") => self.at += 1,
                _ => return Some(self.expression(0)),
            }
        }
    }

    fn expression(&mut self, least: u8) -> Expr {
        if self.depth >= MAX_DEPTH {
            let line = self.toks.get(self.at).map_or(self.line, |token| token.line);
            self.bump();
            return Expr::new(Node::Constant, line);
        }
        self.depth += 1;
        let mut left = self.operand();
        loop {
            let op = self.peek();
            let Some((power, right)) = infix(op).filter(|(power, _)| self.kind() == Kind::Op && *power >= least) else { break };
            self.bump();
            let side = self.expression(if right { power } else { power + 1 });
            left = Expr::binary(op, left, side);
        }
        self.depth -= 1;
        left
    }

    fn operand(&mut self) -> Expr {
        self.newlines();
        let line = self.toks.get(self.at).map_or(self.line, |token| token.line);
        let kind = self.kind();
        let text = self.peek();
        let node = match kind {
            Kind::Str => {
                self.bump();
                Node::Text(unquote(text))
            }
            Kind::Ident => {
                self.bump();
                match text {
                    b"function" => {
                        self.newlines();
                        self.function()
                    }
                    b"if" => {
                        self.newlines();
                        self.branch()
                    }
                    b"for" => {
                        self.newlines();
                        self.for_loop()
                    }
                    b"while" => {
                        self.newlines();
                        let test = self.parens();
                        Node::While(Some(Box::new(test)), Box::new(self.expression(0)))
                    }
                    b"repeat" => Node::While(None, Box::new(self.expression(0))),
                    b"break" | b"next" => Node::Constant,
                    _ if constant(text) => Node::Constant,
                    _ => Node::Name(unquote(text)),
                }
            }
            Kind::Op => {
                if let Some(power) = prefix(text) {
                    self.bump();
                    let operand = self.expression(power);
                    return Expr::new(Node::Merge(vec![operand]), line);
                }
                match text {
                    b"(" => {
                        let inner = self.parens();
                        return self.postfix(inner);
                    }
                    b"{" => self.block(),
                    b"\\" => {
                        self.bump();
                        self.newlines();
                        self.function()
                    }
                    // A closing bracket or a comma belongs to what is around.
                    b")" | b"]" | b"}" | b"," | b";" => return Expr::new(Node::Constant, line),
                    _ => {
                        self.bump();
                        Node::Constant
                    }
                }
            }
            _ => {
                self.bump();
                Node::Constant
            }
        };
        self.postfix(Expr::new(node, line))
    }

    /// `$name`, `@name`, `::name`, `(...)`, `[...]` and `[[...]]` after `base`.
    fn postfix(&mut self, mut base: Expr) -> Expr {
        loop {
            let op = self.peek();
            if self.kind() != Kind::Op {
                return base;
            }
            let line = base.line();
            let node = match op {
                b"$" | b"@" | b"::" | b":::" => {
                    self.bump();
                    self.newlines();
                    let at = self.toks.get(self.at).map_or(line, |token| token.line);
                    match self.kind() {
                        Kind::Ident | Kind::Str => Node::Member(Box::new(base), unquote(self.bump()), at),
                        _ if self.peek() == b"(" => {
                            let field = Arg { name: None, value: Some(self.parens()) };
                            Node::Index(Box::new(base), vec![field])
                        }
                        _ => return base,
                    }
                }
                b"(" => Node::Call(Box::new(base), self.arguments(1)),
                b"[" => Node::Index(Box::new(base), self.arguments(1)),
                b"[[" => Node::Index(Box::new(base), self.arguments(2)),
                _ => return base,
            };
            base = Expr::new(node, line);
        }
    }

    /// Reads what stands between the next bracket and the `closers` brackets
    /// that end it.
    fn bracket<T>(&mut self, closers: usize, read: impl FnOnce(&mut Self) -> T) -> T {
        let outer = std::mem::replace(&mut self.group, true);
        self.bump();
        let out = read(self);
        for _ in 0..closers {
            let next = loop {
                let next = self.peek();
                if matches!(next, b")" | b"]" | b"") || (self.blocks != 0 && next == b"}") {
                    break next;
                }
                self.bump();
            };
            if matches!(next, b")" | b"]") {
                self.bump();
            }
        }
        self.group = outer;
        out
    }

    fn parens(&mut self) -> Expr {
        if self.peek() != b"(" {
            return Expr::new(Node::Constant, self.line);
        }
        self.bracket(1, |reader| reader.expression(0))
    }

    /// The list a bracket opens. `x[, 1]` has two arguments and `f()` none.
    fn arguments(&mut self, closers: usize) -> Vec<Arg> {
        self.bracket(closers, |reader| {
            if matches!(reader.peek(), b")" | b"]" | b"") {
                return Vec::new();
            }
            let mut args = Vec::new();
            loop {
                args.push(reader.argument());
                if reader.peek() != b"," {
                    break;
                }
                reader.bump();
            }
            if args.len() == 1 && args[0].name.is_none() && args[0].value.is_none() {
                args.clear();
            }
            args
        })
    }

    fn argument(&mut self) -> Arg {
        let text = self.peek();
        let mut name = None;
        if matches!(self.kind(), Kind::Ident | Kind::Str) {
            let mut next = self.at + 1;
            while self.toks.get(next).is_some_and(|token| token.kind == Kind::Newline) {
                next += 1;
            }
            if self.raw(next) == b"=" {
                name = Some(unquote(text));
                self.at = next + 1;
            }
        }
        let empty = matches!(self.peek(), b"," | b")" | b"]" | b"");
        Arg { name, value: (!empty).then(|| self.expression(0)) }
    }

    /// `function(x, n = 1) body`, from its parameters on.
    fn function(&mut self) -> Node {
        let mut params = if self.peek() == b"(" { self.arguments(1) } else { Vec::new() };
        for param in &mut params {
            if param.name.is_none() {
                param.name = param.value.take().and_then(|value| value.name());
            }
        }
        let body = self.expression(0);
        Node::Function(Box::new(Function { params, body, end: self.line }))
    }

    fn branch(&mut self) -> Node {
        let test = Box::new(self.parens());
        let then = Box::new(self.expression(0));
        let after = self.at;
        self.newlines();
        if self.kind() == Kind::Ident && self.raw(self.at) == b"else" {
            self.bump();
            return Node::If(test, then, Some(Box::new(self.expression(0))));
        }
        self.at = after;
        Node::If(test, then, None)
    }

    fn for_loop(&mut self) -> Node {
        let (name, over) = if self.peek() == b"(" {
            self.bracket(1, |reader| {
                reader.peek();
                let name = unquote(reader.bump());
                if reader.peek() == b"in" {
                    reader.bump();
                }
                (name, reader.expression(0))
            })
        } else {
            (String::new(), Expr::new(Node::Constant, self.line))
        };
        Node::For(name, Box::new(over), Box::new(self.expression(0)))
    }

    fn block(&mut self) -> Node {
        let group = std::mem::replace(&mut self.group, false);
        self.bump();
        self.blocks += 1;
        let mut items = Vec::new();
        while let Some(item) = self.statement() {
            items.push(item);
        }
        self.blocks -= 1;
        self.bump();
        self.group = group;
        Node::Block(items)
    }
}
