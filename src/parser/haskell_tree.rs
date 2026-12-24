//! The tree both readers of Haskell build: `src/parser/haskell.rs` from tokens
//! and `src/deep_facts/haskell.rs` from the CST. What it records is in
//! `haskell_record.rs`.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, a text, `_`: names nothing.
    Constant,
    /// A variable or a constructor, with the modules before it.
    Name(String),
    /// Between the values of a chain, or alone in parentheses.
    Operator(String),
    /// `f x + y`, in the order it stands there. A pattern and a type are one too.
    Chain(Vec<Expr>),
    /// `(a, b)`, `[a, b]`
    Items(Vec<Expr>),
    /// The `(..)` after a type.
    All,
    /// `(f -> pattern)`
    View(Box<Expr>, Box<Expr>),
    /// `name@pattern`
    As(Box<Expr>, Box<Expr>),
    /// `T {a = 1, b}`
    Record(Box<Expr>, Vec<(String, Option<Expr>)>),
    /// `[a | b <- c, d]`: the result, and what it is made from.
    Comprehension(Vec<Expr>, Vec<Expr>),
    Lambda(Box<Expr>, Box<Expr>),
    /// `\case`
    Cases(Vec<Clause>),
    Case(Box<Expr>, Vec<Clause>),
    /// `if`, also the one with many guards.
    If(Vec<Arm>),
    /// Without a body it is a line of a `do`, or stands in a guard.
    Let(Vec<Expr>, Option<Box<Expr>>),
    Do(Vec<Expr>),
    /// `pattern <- value`
    Bind(Box<Expr>, Box<Expr>),
    Equation(Box<Clause>),
    /// `a, b :: T`
    Signature(Vec<Expr>),
    /// `pattern P x = T x`, and whether it only matches.
    Synonym(Box<Clause>, bool),
    Module(Option<Box<Expr>>),
    /// `module a` in the exports.
    Shown(String),
    Import(Box<Imported>),
    Data(String, Vec<Constructor>),
    Class(Box<Class>),
    /// The type, and what is written for it.
    Instance(String, Vec<Expr>),
    Foreign(String),
}

/// A clause of a function, or an alternative of a `case`.
#[derive(Default)]
pub(crate) struct Clause {
    pub head: Option<Expr>,
    pub arms: Vec<Arm>,
    pub inner: Vec<Expr>,
}

/// What a guard asks, and the value if it holds.
pub(crate) struct Arm {
    pub tests: Vec<Expr>,
    pub value: Expr,
}

pub(crate) struct Constructor {
    pub name: String,
    pub params: Vec<String>,
    pub line: u32,
}

#[derive(Default)]
pub(crate) struct Class {
    pub name: String,
    pub bases: Vec<String>,
    pub body: Vec<Expr>,
}

#[derive(Default)]
pub(crate) struct Imported {
    pub module: String,
    pub alias: Option<String>,
    pub qualified: bool,
    pub hiding: bool,
    pub names: Option<Expr>,
}

/// What an expression or a bracket holds, in order.
pub(crate) enum Piece {
    Value(Expr),
    /// `{a = 1}` belongs to the value before it.
    Fields(Vec<(String, Option<Expr>)>),
    As,
    /// The `@` before a type.
    TypeAt,
    Comma,
    Bar,
    Arrow,
    LeftArrow,
    /// The `module` before a name.
    Shown,
    /// A mark that leaves the values around it the same.
    Other,
}

impl Node {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        match self {
            Node::Constant | Node::Name(_) | Node::Operator(_) | Node::All | Node::Shown(_) | Node::Data(..) | Node::Foreign(_) => {}
            Node::Chain(items) | Node::Items(items) | Node::Do(items) | Node::Signature(items) | Node::Instance(_, items) => {
                items.iter().for_each(see);
            }
            Node::View(left, right) | Node::As(left, right) | Node::Lambda(left, right) | Node::Bind(left, right) => {
                see(left);
                see(right);
            }
            Node::Record(base, fields) => {
                see(base);
                fields.iter().filter_map(|field| field.1.as_ref()).for_each(see);
            }
            Node::Comprehension(results, parts) => results.iter().chain(parts).for_each(see),
            Node::Cases(clauses) => clauses.iter().for_each(|clause| clause.each(see)),
            Node::Case(of, clauses) => {
                see(of);
                clauses.iter().for_each(|clause| clause.each(see));
            }
            Node::If(arms) => arms.iter().for_each(|arm| arm.each(see)),
            Node::Let(items, body) => {
                items.iter().for_each(&mut *see);
                body.iter().for_each(|body| see(body));
            }
            Node::Equation(clause) | Node::Synonym(clause, _) => clause.each(see),
            Node::Module(names) => names.iter().for_each(|names| see(names)),
            Node::Import(import) => import.names.iter().for_each(see),
            Node::Class(class) => class.body.iter().for_each(see),
        }
    }

    /// What stands in parentheses or, if it is a `list`, in brackets.
    pub(crate) fn group(pieces: Vec<Piece>, list: bool) -> Node {
        let mut parts: Vec<Vec<Piece>> = vec![Vec::new()];
        let mut results = None;
        for piece in pieces {
            match piece {
                Piece::Bar if list && results.is_none() => {
                    results = Some(parts.len());
                    parts.push(Vec::new());
                }
                Piece::Comma | Piece::Bar => parts.push(Vec::new()),
                piece => parts.last_mut().expect("one part is always open").push(piece),
            }
        }
        let after = results.map(|results| parts.split_off(results));
        let items: Vec<Expr> = parts.into_iter().filter_map(Expr::part).collect();
        match after {
            Some(after) => Node::Comprehension(items, after.into_iter().filter_map(Expr::part).collect()),
            None => Node::Items(items),
        }
    }

    /// What stands in the braces after a value.
    pub(crate) fn fields(pieces: Vec<Piece>) -> Vec<(String, Option<Expr>)> {
        let (mut fields, mut names) = (Vec::new(), true);
        for piece in pieces {
            match piece {
                Piece::Comma => names = true,
                Piece::Value(value) if names => {
                    if let Node::Name(name) = value.node {
                        fields.push((name, None));
                    }
                    names = false;
                }
                Piece::Value(value) => {
                    if let Some((_, None)) = fields.last() {
                        fields.last_mut().expect("it has just been seen").1 = Some(value);
                    }
                }
                _ => {}
            }
        }
        fields
    }
}

impl Arm {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        self.tests.iter().for_each(&mut *see);
        see(&self.value);
    }
}

impl Clause {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        self.head.iter().for_each(&mut *see);
        self.arms.iter().for_each(|arm| arm.each(see));
        self.inner.iter().for_each(see);
    }
}

/// True for the name of a variable, which is no constructor and of this module.
pub(crate) fn is_variable(name: &str) -> bool {
    !name.starts_with(char::is_uppercase) && !name.starts_with(':')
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

    pub(crate) fn name(text: &[u8], line: u32) -> Expr {
        Expr::new(Node::Name(String::from_utf8_lossy(text).into_owned()), line, line)
    }

    /// `+`, `` `div` ``
    pub(crate) fn operator(text: &[u8], line: u32) -> Expr {
        let text = String::from_utf8_lossy(text);
        Expr::new(Node::Operator(text.trim_matches('`').trim().to_string()), line, line)
    }

    /// The values of `pieces` and the operators between them.
    pub(crate) fn chain(pieces: Vec<Piece>, line: u32, end: u32) -> Expr {
        let mut items: Vec<Expr> = Vec::new();
        let (mut names, mut skips) = (false, false);
        for piece in pieces {
            match piece {
                Piece::TypeAt => skips = true,
                Piece::As => names = !items.is_empty(),
                Piece::Value(_) if skips => skips = false,
                Piece::Value(value) => match items.pop_if(|_| names) {
                    Some(name) => {
                        let (line, end) = (name.line, value.end);
                        items.push(Expr::new(Node::As(Box::new(name), Box::new(value)), line, end));
                        names = false;
                    }
                    None => items.push(value),
                },
                Piece::Fields(fields) => {
                    let Some(base) = items.pop() else { continue };
                    let made = |base: Expr| {
                        let line = base.line;
                        Expr::new(Node::Record(Box::new(base), fields), line, end)
                    };
                    let line = base.line;
                    items.push(match base.node {
                        // `name@T {a = 1}`
                        Node::As(name, inner) => Expr::new(Node::As(name, Box::new(made(*inner))), line, end),
                        _ => made(base),
                    });
                }
                _ => {}
            }
        }
        match items.len() {
            0 => Expr::nothing(line, end),
            1 => items.remove(0),
            _ => Expr::new(Node::Chain(items), line, end),
        }
    }

    /// What stands between two commas of a bracket.
    fn part(pieces: Vec<Piece>) -> Option<Expr> {
        let mark = pieces.iter().find(|piece| matches!(piece, Piece::Arrow | Piece::LeftArrow | Piece::Shown));
        let make = match mark {
            Some(Piece::Arrow) => Some(Node::View as fn(Box<Expr>, Box<Expr>) -> Node),
            Some(Piece::LeftArrow) => Some(Node::Bind as fn(Box<Expr>, Box<Expr>) -> Node),
            _ => None,
        };
        let shown = matches!(mark, Some(Piece::Shown));
        let mut values = pieces.into_iter().filter_map(|piece| match piece {
            Piece::Value(value) => Some(value),
            _ => None,
        });
        let first = values.next()?;
        let (line, end) = (first.line, first.end);
        if let (true, Node::Name(name)) = (shown, &first.node) {
            return Some(Expr::new(Node::Shown(name.clone()), line, end));
        }
        match (make, values.next()) {
            (Some(make), Some(second)) => {
                let end = second.end;
                Some(Expr::new(make(Box::new(first), Box::new(second)), line, end))
            }
            (_, Some(second)) => {
                let items: Vec<Expr> = [first, second].into_iter().chain(values).collect();
                Some(Expr::new(Node::Items(items), line, end))
            }
            _ => Some(first),
        }
    }
}
