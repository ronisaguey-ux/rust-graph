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
    /// True when `params` are named record fields (`C { f :: T }`), which
    /// Haskell also declares as top-level selector functions.
    pub is_record: bool,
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

    /// `pattern <- value`, `value`
    pub(crate) fn statement(left: Expr, right: Option<Expr>) -> Expr {
        let Some(right) = right else { return left };
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Bind(Box::new(left), Box::new(right)), line, end)
    }

    /// A line of a block of declarations that starts with no word of its own.
    pub(crate) fn equation(mut heads: Vec<Expr>, typed: bool, clause: Clause, line: u32, end: u32) -> Expr {
        if clause.arms.is_empty() && clause.inner.is_empty() {
            if typed {
                return Expr::new(Node::Signature(heads), line, end);
            }
            return if heads.is_empty() { Expr::nothing(line, end) } else { heads.swap_remove(0) };
        }
        let head = (!heads.is_empty()).then(|| heads.swap_remove(0));
        Expr::new(Node::Equation(Box::new(Clause { head, ..clause })), line, end)
    }

    pub(crate) fn clause(&self) -> Option<&Clause> {
        match &self.node {
            Node::Equation(clause) => Some(clause),
            _ => None,
        }
    }

    /// `foreign import ccall "sin" name :: T`
    pub(crate) fn foreign(names: Vec<Expr>, line: u32, end: u32) -> Expr {
        let exports = names.first().and_then(Expr::named) == Some("export");
        let name = names.last().and_then(Expr::named).filter(|_| !exports);
        Expr::new(name.map_or(Node::Constant, |name| Node::Foreign(name.to_string())), line, end)
    }

    fn named(&self) -> Option<&str> {
        match &self.node {
            Node::Name(name) | Node::Operator(name) => Some(name),
            Node::Items(items) if items.len() == 1 => items[0].named(),
            _ => None,
        }
    }

    pub(crate) fn items(&self) -> &[Expr] {
        match &self.node {
            Node::Chain(items) => items,
            _ => std::slice::from_ref(self),
        }
    }

    fn is_operator(&self, wanted: &str) -> bool {
        matches!(&self.node, Node::Operator(name) if name == wanted)
    }

    /// A type without the variables, the constraints and the kind around it.
    fn plain_type(&self) -> &[Expr] {
        let mut items = self.items();
        if items.first().is_some_and(|first| first.is_operator("forall")) {
            let dot = items.iter().position(|item| item.is_operator("."));
            items = &items[dot.map_or(0, |dot| dot + 1)..];
        }
        if let Some(arrow) = items.iter().rposition(|item| item.is_operator("=>")) {
            items = &items[arrow + 1..];
        }
        let kind = items.iter().position(|item| item.is_operator("::"));
        &items[..kind.unwrap_or(items.len())]
    }

    /// The first type that is named in it.
    fn first_type(&self) -> Option<&str> {
        match &self.node {
            Node::Name(name) if !is_variable(name) => Some(name.rsplit('.').next().unwrap_or(name)),
            Node::Chain(items) | Node::Items(items) => items.iter().find_map(Expr::first_type),
            _ => None,
        }
    }

    /// The constructor that a declaration describes.
    pub(crate) fn constructor(&self) -> Option<Constructor> {
        let items = self.plain_type();
        let first = items.first()?;
        let line = first.line;
        let infix = items.iter().skip(1).filter_map(|item| match &item.node {
            Node::Operator(name) if !is_variable(name) => Some(name),
            _ => None,
        });
        if let Some(name) = { infix }.next() {
            return Some(Constructor { name: name.clone(), params: vec!["_".to_string(); 2], is_record: false, line });
        }
        let (name, params, is_record) = match &first.node {
            Node::Record(base, fields) => (base.named()?, fields.iter().map(|field| field.0.clone()).collect(), true),
            _ => (first.named()?, vec!["_".to_string(); items.len() - 1], false),
        };
        (!is_variable(name)).then(|| Constructor { name: name.to_string(), params, is_record, line })
    }

    /// `data`, `newtype`, `type`: what is declared, and the ways to make it.
    pub(crate) fn data(head: &Expr, made: &[Expr], body: &[Expr], line: u32, end: u32) -> Expr {
        let mut items = head.plain_type();
        match items.first().and_then(Expr::named) {
            Some("family") => items = &items[1..],
            Some("role") => return Expr::nothing(line, end),
            _ => {}
        }
        let infix = items.iter().skip(1).find(|item| matches!(item.node, Node::Operator(_)));
        let name = infix.or(items.first()).and_then(Expr::named).unwrap_or_default().to_string();
        let mut constructors: Vec<Constructor> = made.iter().filter_map(Expr::constructor).collect();
        for item in body {
            if let Node::Signature(names) = &item.node {
                constructors.extend(names.iter().filter_map(Expr::constructor));
            }
        }
        Expr::new(Node::Data(name, constructors), line, end)
    }

    pub(crate) fn class(head: &Expr, body: Vec<Expr>, line: u32, end: u32) -> Expr {
        let named = |items: &[Expr]| items.iter().find_map(Expr::first_type).map(str::to_string);
        let name = named(head.plain_type()).unwrap_or_default();
        let around = head.items().iter().position(|item| item.is_operator("=>")).unwrap_or(0);
        let mut bases = Vec::new();
        match &head.items()[..around] {
            [Expr { node: Node::Items(items), .. }] => bases.extend(items.iter().filter_map(|item| named(item.items()))),
            items => bases.extend(named(items)),
        }
        Expr::new(Node::Class(Box::new(Class { name, bases, body })), line, end)
    }

    pub(crate) fn instance(head: &Expr, body: Vec<Expr>, line: u32, end: u32) -> Expr {
        let items = head.plain_type();
        let of = items.iter().skip(1).find_map(Expr::first_type).or_else(|| items.first()?.first_type());
        Expr::new(Node::Instance(of.unwrap_or_default().to_string(), body), line, end)
    }

    /// True if a pattern binds at least one variable.
    pub(crate) fn has_declared(&self) -> bool {
        match &self.node {
            Node::Name(name) => is_variable(name),
            Node::Chain(items) | Node::Items(items) => items.iter().any(Expr::has_declared),
            Node::View(_, pattern) => pattern.has_declared(),
            Node::As(left, right) => left.has_declared() || right.has_declared(),
            Node::Record(_, fields) => fields.iter().any(|(_, value)| value.as_ref().map_or(true, Expr::has_declared)),
            _ => false,
        }
    }

    /// The variables a pattern stores into.
    pub(crate) fn declared(&self, names: &mut Vec<String>) {
        match &self.node {
            Node::Name(name) if is_variable(name) && !names.contains(name) => names.push(name.clone()),
            Node::Chain(items) | Node::Items(items) => items.iter().for_each(|item| item.declared(names)),
            Node::View(_, pattern) => pattern.declared(names),
            Node::As(left, right) => {
                left.declared(names);
                right.declared(names);
            }
            Node::Record(_, fields) => {
                for (name, value) in fields {
                    match value {
                        Some(value) => value.declared(names),
                        None if !names.contains(name) => names.push(name.clone()),
                        None => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// The function or the value that the left side of an equation defines, and
    /// what it is handed; none for a pattern.
    pub(crate) fn defines(&self) -> Option<(&str, Vec<&[Expr]>)> {
        let items = self.items();
        let infix = items.iter().position(|item| matches!(&item.node, Node::Operator(name) if is_variable(name)));
        if let Some(at) = infix.filter(|at| *at > 0 && at + 1 < items.len()) {
            return Some((items[at].named()?, vec![&items[..at], &items[at + 1..]]));
        }
        if items.iter().skip(1).any(|item| matches!(item.node, Node::Operator(_))) {
            return None;
        }
        let first = items.first()?;
        let mut found = match &first.node {
            Node::Name(name) if is_variable(name) && !name.contains('.') => (name.as_str(), Vec::new()),
            Node::Items(inner) if inner.len() == 1 => match &inner[0].node {
                Node::Operator(name) => (name.as_str(), Vec::new()),
                _ => inner[0].defines().filter(|found| !found.1.is_empty())?,
            },
            _ => return None,
        };
        found.1.extend(items[1..].iter().map(std::slice::from_ref));
        Some(found)
    }
}
