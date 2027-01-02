//! The tree both readers of Erlang build: `src/parser/erlang.rs` from tokens
//! and `src/deep_facts/erlang.rs` from the CST. What it records is in
//! `erlang_record.rs`.

use std::borrow::Cow;

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr<'a> {
    pub node: Node<'a>,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node<'a> {
    /// A type, a character: names nothing.
    Constant,
    Number(usize),
    Text(&'a [u8]),
    Atom(Cow<'a, str>),
    Variable(Cow<'a, str>),
    /// `?NAME`
    Macro(Cow<'a, str>),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr<'a>>),
    /// `[a, b]`, `{a, b}`
    List(Vec<Expr<'a>>),
    /// `(a)`, and what a `fun` is handed.
    Group(Vec<Expr<'a>>),
    Binary(Vec<Expr<'a>>),
    /// `[a || b <- c, d]`: the result and what it is made from.
    Comprehension(Vec<Expr<'a>>, Vec<Expr<'a>>),
    /// `#r{a = 1}`, `X#{a => 1}`: what it starts from, and the fields.
    Record(Option<Box<Expr<'a>>>, Vec<Expr<'a>>),
    /// `X#r.a`
    Field(Box<Expr<'a>>, Cow<'a, str>),
    /// `a:b`: a function of a module, or what a `catch` matches.
    Remote(Box<Expr<'a>>, Box<Expr<'a>>),
    Call(Box<Expr<'a>>, Vec<Expr<'a>>),
    /// `a => b`, and `a = b` in a record.
    Pair(Box<Expr<'a>>, Box<Expr<'a>>),
    Generator(Box<Expr<'a>>, Box<Expr<'a>>),
    Match(Box<Expr<'a>>, Box<Expr<'a>>),
    Body(Vec<Expr<'a>>),
    /// What a `case` looks at, and its clauses. An `if` and a `receive` look at
    /// nothing.
    Case(Box<Expr<'a>>, Vec<Clause<'a>>),
    Try(Box<Try<'a>>),
    Fun(Vec<Clause<'a>>),
    /// `fun f/1`, `fun m:f/1`
    Refer(Box<Expr<'a>>),
    Function(Vec<Clause<'a>>),
    /// `-name(...)`
    Attribute(Cow<'a, str>, Vec<Expr<'a>>),
}

pub(crate) struct Clause<'a> {
    pub head: Option<Expr<'a>>,
    pub tests: Vec<Expr<'a>>,
    pub body: Option<Expr<'a>>,
}

/// `try`, and `maybe`, whose `else` handles a match that failed.
pub(crate) struct Try<'a> {
    pub body: Expr<'a>,
    pub arms: Vec<Clause<'a>>,
    pub handlers: Vec<Clause<'a>>,
    pub last: Option<Expr<'a>>,
}

/// What a bracket or an attribute holds, in order.
pub(crate) enum Piece<'a> {
    Value(Expr<'a>),
    Comma,
    Bars,
    /// A `;`, a `->`, a `when` or an operator without its sides.
    Other,
}

impl<'a> Clause<'a> {
    fn each(&self, see: &mut dyn FnMut(&Expr<'a>)) {
        self.head.iter().chain(&self.tests).chain(&self.body).for_each(see);
    }

    /// What the function or the `fun` is handed.
    pub(crate) fn args(&self) -> &[Expr<'a>] {
        match self.head.as_ref().map(|head| &head.node) {
            Some(Node::Call(_, args) | Node::Group(args)) => args,
            _ => &[],
        }
    }

    /// The name of the function, and of a `fun` that has one.
    pub(crate) fn name(&self) -> Option<&str> {
        match &self.head.as_ref()?.node {
            Node::Call(callee, _) => callee.name(),
            _ => None,
        }
    }
}

impl<'a> Node<'a> {
    fn each(&self, see: &mut dyn FnMut(&Expr<'a>)) {
        match self {
            Node::Constant | Node::Number(_) | Node::Text(_) | Node::Atom(_) | Node::Variable(_) | Node::Macro(_) => {}
            Node::Merge(items) | Node::List(items) | Node::Group(items) | Node::Binary(items) | Node::Body(items) => {
                items.iter().for_each(see);
            }
            Node::Attribute(_, items) => items.iter().for_each(see),
            Node::Comprehension(results, parts) => results.iter().chain(parts).for_each(see),
            Node::Record(base, items) => {
                base.iter().for_each(|base| see(base));
                items.iter().for_each(see);
            }
            Node::Field(inner, _) | Node::Refer(inner) => see(inner),
            Node::Call(callee, args) => {
                see(callee);
                args.iter().for_each(see);
            }
            Node::Remote(left, right) | Node::Pair(left, right) | Node::Generator(left, right) | Node::Match(left, right) => {
                see(left);
                see(right);
            }
            Node::Case(of, clauses) => {
                see(of);
                clauses.iter().for_each(|clause| clause.each(see));
            }
            Node::Fun(clauses) | Node::Function(clauses) => clauses.iter().for_each(|clause| clause.each(see)),
            Node::Try(parts) => {
                see(&parts.body);
                parts.arms.iter().chain(&parts.handlers).for_each(|clause| clause.each(see));
                parts.last.iter().for_each(see);
            }
        }
    }
}

impl<'a> Expr<'a> {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node<'a>, line: u32, end: u32) -> Expr<'a> {
        let mut below = 0;
        node.each(&mut |inner| below = below.max(inner.height));
        if below >= MAX_DEPTH {
            return Expr::nothing(line, end);
        }
        Expr { node, line, end, height: below + 1 }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr<'a> {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    /// `op inner`. An operator before a value leaves what it names the same.
    pub(crate) fn prefixed(inner: Expr<'a>, line: u32) -> Expr<'a> {
        Expr { line, ..inner }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(op: &[u8], left: Expr<'a>, right: Expr<'a>) -> Expr<'a> {
        let (line, end) = (left.line, right.end);
        let node = match op {
            // What stands after it is a type.
            b"::" => return Expr { end, ..left },
            b"=" | b"?=" => Node::Match(Box::new(left), Box::new(right)),
            b"=>" | b":=" => Node::Pair(Box::new(left), Box::new(right)),
            b"<-" | b"<=" | b"<:-" | b"<:=" => Node::Generator(Box::new(left), Box::new(right)),
            _ => match left.node {
                Node::Merge(mut items) if right.height < MAX_DEPTH => {
                    let height = left.height.max(right.height + 1);
                    items.push(right);
                    return Expr { node: Node::Merge(items), line, end, height };
                }
                node => Node::Merge(vec![Expr { node, ..left }, right]),
            },
        };
        Expr::new(node, line, end)
    }

    /// `module:function`
    pub(crate) fn remote(left: Expr<'a>, right: Expr<'a>) -> Expr<'a> {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Remote(Box::new(left), Box::new(right)), line, end)
    }

    pub(crate) fn call_args(callee: Expr<'a>, args: Vec<Expr<'a>>, end: u32) -> Expr<'a> {
        let line = callee.line;
        Expr::new(Node::Call(Box::new(callee), args), line, end)
    }

    /// `#name{...}`, `#{K => V || ...}`, or `#name.field` after `base`.
    pub(crate) fn record(
        base: Option<Expr<'a>>,
        fields: Option<Vec<Piece<'a>>>,
        field: Option<Cow<'a, str>>,
        line: u32,
        end: u32,
    ) -> Expr<'a> {
        let base = base.map(Box::new);
        let node = match (fields, field, base) {
            (Some(mut fields), _, None) if fields.iter().any(|piece| matches!(piece, Piece::Bars)) => {
                let bars = fields.iter().position(|piece| matches!(piece, Piece::Bars)).unwrap();
                let parts = fields.split_off(bars);
                Node::Comprehension(listed(fields), listed(parts))
            }
            (Some(fields), _, base) => return Self::record_items(base, listed(fields), line, end),
            (None, Some(field), Some(base)) => Node::Field(base, field),
            (None, None, Some(base)) => return *base,
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    pub(crate) fn record_items(
        base: Option<Box<Expr<'a>>>,
        mut fields: Vec<Expr<'a>>,
        line: u32,
        end: u32,
    ) -> Expr<'a> {
        for field in &mut fields {
            if let Node::Match(_, _) = field.node {
                let old = std::mem::replace(&mut field.node, Node::Constant);
                if let Node::Match(name, value) = old {
                    field.node = Node::Pair(name, value);
                }
            }
        }
        Expr::new(Node::Record(base, fields), line, end)
    }

    /// `?line f(x)`: a macro without arguments is part of the text it stands
    /// before, and otherwise a remark about the code there.
    pub(crate) fn after_macro(before: Expr<'a>, follower: Expr<'a>) -> Expr<'a> {
        match follower.node {
            Node::Text(_) | Node::Macro(_) | Node::Merge(_) => Expr::infix(b"", before, follower),
            node => Expr { node, ..follower },
        }
    }

    pub(crate) fn refer(inner: Expr<'a>, line: u32, end: u32) -> Expr<'a> {
        let name = match inner.node {
            Node::Merge(mut parts) => parts.swap_remove(0),
            node => Expr { node, ..inner },
        };
        Expr::new(Node::Refer(Box::new(name)), line, end)
    }

    /// `-name(a, b).`, `-name a.`: `text` is the `-` and the name.
    pub(crate) fn attribute_items(text: &'a [u8], mut items: Vec<Expr<'a>>, line: u32, end: u32) -> Expr<'a> {
        let trimmed = match text.iter().position(|&b| b != b'-' && b > b' ') {
            Some(at) => &text[at..],
            None => b"",
        };
        let name = String::from_utf8_lossy(trimmed);
        if let [Expr { node: Node::Group(inner), .. }] = &mut items[..] {
            items = std::mem::take(inner);
        }
        Expr::new(Node::Attribute(name, items), line, end)
    }

    /// What is in the parentheses around one expression.
    pub(crate) fn bare(&self) -> &Expr<'a> {
        match &self.node {
            Node::Group(items) if items.len() == 1 => items[0].bare(),
            _ => self,
        }
    }

    /// The name that an atom, a variable or a macro is.
    pub(crate) fn name(&self) -> Option<&str> {
        match &self.bare().node {
            Node::Atom(name) | Node::Variable(name) | Node::Macro(name) => Some(name.as_ref()),
            _ => None,
        }
    }

    /// The variables a pattern stores into.
    pub(crate) fn declared<'b>(&'b self, names: &mut Vec<&'b str>) {
        match &self.node {
            Node::Variable(name) if name != "_" && !names.contains(&name.as_ref()) => names.push(name.as_ref()),
            Node::Merge(items) | Node::List(items) | Node::Group(items) => items.iter().for_each(|item| item.declared(names)),
            // `<<Name:Size/binary>>` reads the size.
            Node::Binary(items) => items.iter().for_each(|item| item.sized().declared(names)),
            Node::Record(_, items) => items.iter().for_each(|item| item.declared(names)),
            Node::Pair(_, value) => value.declared(names),
            Node::Match(left, right) | Node::Remote(left, right) => {
                left.declared(names);
                right.declared(names);
            }
            Node::Call(callee, args) if matches!(callee.node, Node::Macro(_)) => args.iter().for_each(|arg| arg.declared(names)),
            _ => {}
        }
    }

    pub(crate) fn sized(&self) -> &Expr<'a> {
        match &self.node {
            Node::Merge(items) => items[0].sized(),
            Node::Remote(value, _) => value,
            _ => self,
        }
    }

    /// The size expression of a binary segment (`<<Name:Size/binary>>`).
    pub(crate) fn size_expr(&self) -> Option<&Expr<'a>> {
        match &self.node {
            Node::Merge(items) => items.first().and_then(Expr::size_expr),
            Node::Remote(_, size) => Some(size),
            _ => None,
        }
    }
}

impl<'a> Node<'a> {
    /// What a bracket that opens with `open` is.
    pub(crate) fn bracket(open: &[u8], pieces: Vec<Piece<'a>>) -> Node<'a> {
        if let Some(bars) = pieces.iter().position(|piece| matches!(piece, Piece::Bars)) {
            let mut results = pieces;
            let parts = results.split_off(bars);
            return Node::Comprehension(listed(results), listed(parts));
        }
        Self::bracket_items(open, listed(pieces))
    }

    pub(crate) fn bracket_items(open: &[u8], items: Vec<Expr<'a>>) -> Node<'a> {
        match open {
            b"(" => Node::Group(items),
            b"<<" => Node::Binary(items),
            _ => Node::List(items),
        }
    }

    /// `f`, `'f'`, `F`
    pub(crate) fn atom(text: &'a [u8]) -> Node<'a> {
        Node::Atom(unquoted(text))
    }

    pub(crate) fn variable(text: &'a [u8]) -> Node<'a> {
        Node::Variable(unquoted(text))
    }

    /// `??NAME` is the text of an argument.
    pub(crate) fn of_macro(text: &'a [u8]) -> Node<'a> {
        match text {
            [b'?', b'?', ..] => Node::Constant,
            [_, name @ ..] => Node::Macro(unquoted(name.trim_ascii_start())),
            [] => Node::Constant,
        }
    }

    pub(crate) fn constant(text: &[u8]) -> Node<'a> {
        if text.is_empty() || !text[0].is_ascii_digit() {
            return Node::Constant;
        }
        let mut n = 0usize;
        for &b in text {
            if !b.is_ascii_digit() {
                return Node::Constant;
            }
            match n.checked_mul(10).and_then(|v| v.checked_add((b - b'0') as usize)) {
                Some(next) => n = next,
                None => return Node::Constant,
            }
        }
        Node::Number(n)
    }

    pub(crate) fn text(text: &'a [u8]) -> Node<'a> {
        Node::Text(text)
    }
}

/// A name without the quotes around it.
pub(crate) fn unquoted<'a>(text: &'a [u8]) -> Cow<'a, str> {
    let inner = text.strip_prefix(b"'").and_then(|text| text.strip_suffix(b"'")).unwrap_or(text);
    String::from_utf8_lossy(inner)
}

/// The expressions between the commas. `a when b` is one of them.
fn listed<'a>(pieces: Vec<Piece<'a>>) -> Vec<Expr<'a>> {
    let mut items: Vec<Expr<'a>> = Vec::new();
    let mut joins = false;
    for piece in pieces {
        match piece {
            Piece::Value(value) => match items.pop_if(|_| joins) {
                Some(before) => items.push(Expr::infix(b"", before, value)),
                None => items.push(value),
            },
            Piece::Comma | Piece::Bars => {
                joins = false;
                continue;
            }
            Piece::Other => continue,
        }
        joins = true;
    }
    items
}
