//! The tree both readers of Erlang build: `src/parser/erlang.rs` from tokens
//! and `src/deep_facts/erlang.rs` from the CST. What it records is in
//! `erlang_record.rs`.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A type, a character: names nothing.
    Constant,
    Number(usize),
    Text(String),
    Atom(String),
    Variable(String),
    /// `?NAME`
    Macro(String),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// `[a, b]`, `{a, b}`
    List(Vec<Expr>),
    /// `(a)`, and what a `fun` is handed.
    Group(Vec<Expr>),
    Binary(Vec<Expr>),
    /// `[a || b <- c, d]`: the result and what it is made from.
    Comprehension(Vec<Expr>, Vec<Expr>),
    /// `#r{a = 1}`, `X#{a => 1}`: what it starts from, and the fields.
    Record(Option<Box<Expr>>, Vec<Expr>),
    /// `X#r.a`
    Field(Box<Expr>, String),
    /// `a:b`: a function of a module, or what a `catch` matches.
    Remote(Box<Expr>, Box<Expr>),
    Call(Box<Expr>, Vec<Expr>),
    /// `a => b`, and `a = b` in a record.
    Pair(Box<Expr>, Box<Expr>),
    Generator(Box<Expr>, Box<Expr>),
    Match(Box<Expr>, Box<Expr>),
    Body(Vec<Expr>),
    /// What a `case` looks at, and its clauses. An `if` and a `receive` look at
    /// nothing.
    Case(Box<Expr>, Vec<Clause>),
    Try(Box<Try>),
    Fun(Vec<Clause>),
    /// `fun f/1`, `fun m:f/1`
    Refer(Box<Expr>),
    Function(Vec<Clause>),
    /// `-name(...)`
    Attribute(String, Vec<Expr>),
}

pub(crate) struct Clause {
    pub head: Option<Expr>,
    pub tests: Vec<Expr>,
    pub body: Option<Expr>,
}

/// `try`, and `maybe`, whose `else` handles a match that failed.
pub(crate) struct Try {
    pub body: Expr,
    pub arms: Vec<Clause>,
    pub handlers: Vec<Clause>,
    pub last: Option<Expr>,
}

/// What a bracket or an attribute holds, in order.
pub(crate) enum Piece {
    Value(Expr),
    Comma,
    Bars,
    /// A `;`, a `->`, a `when` or an operator without its sides.
    Other,
}

impl Clause {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        self.head.iter().chain(&self.tests).chain(&self.body).for_each(see);
    }

    /// What the function or the `fun` is handed.
    pub(crate) fn args(&self) -> &[Expr] {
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

impl Node {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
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

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32, end: u32) -> Expr {
        let mut below = 0;
        node.each(&mut |inner| below = below.max(inner.height));
        if below >= MAX_DEPTH {
            return Expr::nothing(line, end);
        }
        Expr { node, line, end, height: below + 1 }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    /// `op inner`. An operator before a value leaves what it names the same.
    pub(crate) fn prefixed(inner: Expr, line: u32) -> Expr {
        Expr { line, ..inner }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(op: &[u8], left: Expr, right: Expr) -> Expr {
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
    pub(crate) fn remote(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Remote(Box::new(left), Box::new(right)), line, end)
    }

    pub(crate) fn call(callee: Expr, pieces: Vec<Piece>, end: u32) -> Expr {
        let line = callee.line;
        Expr::new(Node::Call(Box::new(callee), listed(pieces)), line, end)
    }

    /// `#name{...}` or `#name.field` after `base`.
    pub(crate) fn record(base: Option<Expr>, fields: Option<Vec<Piece>>, field: Option<String>, line: u32, end: u32) -> Expr {
        let base = base.map(Box::new);
        let node = match (fields, field, base) {
            (Some(fields), _, base) => {
                let fields = listed(fields).into_iter().map(|field| match field.node {
                    Node::Match(name, value) => Expr { node: Node::Pair(name, value), ..field },
                    node => Expr { node, ..field },
                });
                Node::Record(base, fields.collect())
            }
            (None, Some(field), Some(base)) => Node::Field(base, field),
            (None, None, Some(base)) => return *base,
            _ => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// `?line f(x)`: a macro without arguments is part of the text it stands
    /// before, and otherwise a remark about the code there.
    pub(crate) fn after_macro(before: Expr, follower: Expr) -> Expr {
        match follower.node {
            Node::Text(_) | Node::Macro(_) | Node::Merge(_) => Expr::infix(b"", before, follower),
            node => Expr { node, ..follower },
        }
    }

    pub(crate) fn refer(inner: Expr, line: u32, end: u32) -> Expr {
        let name = match inner.node {
            Node::Merge(mut parts) => parts.swap_remove(0),
            node => Expr { node, ..inner },
        };
        Expr::new(Node::Refer(Box::new(name)), line, end)
    }

    /// `-name(a, b).`, `-name a.`: `text` is the `-` and the name.
    pub(crate) fn attribute(text: &[u8], pieces: Vec<Piece>, line: u32, end: u32) -> Expr {
        let name = String::from_utf8_lossy(text).trim_start_matches(|first: char| first == '-' || first <= ' ').to_string();
        let mut items = listed(pieces);
        if let [Expr { node: Node::Group(inner), .. }] = &mut items[..] {
            items = std::mem::take(inner);
        }
        Expr::new(Node::Attribute(name, items), line, end)
    }

    /// What is in the parentheses around one expression.
    pub(crate) fn bare(&self) -> &Expr {
        match &self.node {
            Node::Group(items) if items.len() == 1 => items[0].bare(),
            _ => self,
        }
    }

    /// The name that an atom, a variable or a macro is.
    pub(crate) fn name(&self) -> Option<&str> {
        match &self.bare().node {
            Node::Atom(name) | Node::Variable(name) | Node::Macro(name) => Some(name),
            _ => None,
        }
    }

    /// The variables a pattern stores into.
    pub(crate) fn declared(&self, names: &mut Vec<String>) {
        match &self.node {
            Node::Variable(name) if name != "_" && !names.contains(name) => names.push(name.clone()),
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

    fn sized(&self) -> &Expr {
        match &self.node {
            Node::Merge(items) => items[0].sized(),
            Node::Remote(value, _) => value,
            _ => self,
        }
    }
}

impl Node {
    /// What a bracket that opens with `open` is.
    pub(crate) fn bracket(open: &[u8], pieces: Vec<Piece>) -> Node {
        if let Some(bars) = pieces.iter().position(|piece| matches!(piece, Piece::Bars)) {
            let mut results = pieces;
            let parts = results.split_off(bars);
            return Node::Comprehension(listed(results), listed(parts));
        }
        let items = listed(pieces);
        match open {
            b"(" => Node::Group(items),
            b"<<" => Node::Binary(items),
            _ => Node::List(items),
        }
    }

    /// `f`, `'f'`, `F`
    pub(crate) fn atom(text: &[u8]) -> Node {
        Node::Atom(unquoted(text))
    }

    pub(crate) fn variable(text: &[u8]) -> Node {
        Node::Variable(unquoted(text))
    }

    /// `??NAME` is the text of an argument.
    pub(crate) fn of_macro(text: &[u8]) -> Node {
        match text {
            [b'?', b'?', ..] => Node::Constant,
            [_, name @ ..] => Node::Macro(unquoted(name.trim_ascii_start())),
            [] => Node::Constant,
        }
    }

    pub(crate) fn constant(text: &[u8]) -> Node {
        std::str::from_utf8(text).ok().and_then(|text| text.parse().ok()).map_or(Node::Constant, Node::Number)
    }

    pub(crate) fn text(text: &[u8]) -> Node {
        Node::Text(String::from_utf8_lossy(text).trim_matches('"').to_string())
    }
}

/// A name without the quotes around it.
pub(crate) fn unquoted(text: &[u8]) -> String {
    let inner = text.strip_prefix(b"'").and_then(|text| text.strip_suffix(b"'")).unwrap_or(text);
    String::from_utf8_lossy(inner).into_owned()
}

/// The expressions between the commas. `a when b` is one of them.
fn listed(pieces: Vec<Piece>) -> Vec<Expr> {
    let mut items: Vec<Expr> = Vec::new();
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
