//! The tree both Julia readers build: `src/parser/julia.rs` from tokens and
//! `src/deep_facts/julia.rs` from the CST. What it records is in
//! `julia_record.rs`.

use super::fortran::MAX_DEPTH;
use crate::lexer::julia_operators::{operator, spelled};

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, a symbol, `nothing`: names nothing.
    Constant,
    Text(String),
    Name(String),
    /// `+` where a value stands.
    Operator(String),
    /// `$x` in quoted code.
    Interpolated(Box<Expr>),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// What parentheses or commas hold together, also when it is one thing.
    Tuple(Vec<Expr>),
    /// `a.b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    /// An argument that assigns is a keyword argument.
    Call(Box<Expr>, Vec<Expr>),
    /// `f(x) do y ... end`: the call and the block.
    Do(Box<Expr>, Box<Expr>),
    /// `@m a b`, by the name it is written with.
    Macro(String, Vec<Expr>),
    Index(Box<Expr>, Vec<Expr>),
    /// `T{A, B}`
    Curly(Box<Expr>, Vec<Expr>),
    /// `x::T`, or `::T` alone.
    Typed(Option<Box<Expr>>, Box<Expr>),
    Where(Box<Expr>),
    Pipe(Box<Expr>, Box<Expr>),
    /// The target and the value, and whether the target is also read.
    Assign(Box<Expr>, Box<Expr>, bool),
    /// `x -> y`
    Lambda(Box<Expr>, Box<Expr>),
    /// `function f(x) ... end`: the signature and the body.
    Function(Box<Expr>, Box<Expr>),
    /// `macro m(x) ... end`
    MacroDefinition(Box<Expr>, Box<Expr>),
    /// `struct A <: B ... end`, `abstract type A end`
    Type(Box<Expr>, Box<Expr>),
    Module(Box<Expr>, Box<Expr>),
    /// The test and the two arms.
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    /// Each target with what it runs over, then the body.
    For(Vec<(Expr, Expr)>, Box<Expr>),
    While(Box<Expr>, Box<Expr>),
    Try(Box<Try>),
    Block(Vec<Expr>),
    Return(Option<Box<Expr>>),
    /// `const`, `global`, `local`
    Declare(Box<Expr>),
    Import(Vec<Path>),
}

pub(crate) struct Try {
    pub body: Expr,
    /// The name the error gets, and the handler.
    pub catch: Option<(Option<String>, Expr)>,
    pub other: Option<Expr>,
    pub last: Option<Expr>,
}

/// One path of an `import`: `..A.b as c`.
pub(crate) struct Path {
    pub module: String,
    pub alias: Option<String>,
    /// A `:` follows, so the other paths are names in this one.
    pub from: bool,
}

impl Path {
    /// `dots`, then the names of `parts`.
    pub(crate) fn new(dots: &[u8], parts: &[Expr], alias: Option<String>) -> Path {
        let mut module = String::with_capacity(dots.len() + parts.len() * 8);
        module.push_str(&String::from_utf8_lossy(dots));
        let mut first = true;
        for part in parts {
            if let Some(name) = part.imported() {
                if !first {
                    module.push('.');
                }
                first = false;
                module.push_str(&name);
            }
        }
        Path { module, alias, from: false }
    }
}

impl Node {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        match self {
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Operator(_) | Node::Import(_) | Node::Return(None) => {}
            Node::Merge(items) | Node::Tuple(items) | Node::Block(items) | Node::Macro(_, items) => items.iter().for_each(see),
            Node::Interpolated(inner) | Node::Member(inner, ..) | Node::Where(inner) | Node::Declare(inner) => see(inner),
            Node::Return(Some(inner)) | Node::Typed(None, inner) => see(inner),
            Node::Call(base, items) | Node::Index(base, items) | Node::Curly(base, items) => {
                see(base);
                items.iter().for_each(see);
            }
            Node::Do(left, right) | Node::Typed(Some(left), right) | Node::Pipe(left, right) | Node::Assign(left, right, _) => {
                see(left);
                see(right);
            }
            Node::Lambda(left, right) | Node::Function(left, right) | Node::MacroDefinition(left, right) => {
                see(left);
                see(right);
            }
            Node::Type(left, right) | Node::Module(left, right) | Node::While(left, right) => {
                see(left);
                see(right);
            }
            Node::If(test, then, other) => {
                see(test);
                see(then);
                other.iter().for_each(|other| see(other));
            }
            Node::For(over, body) => {
                for (target, over) in over {
                    see(target);
                    see(over);
                }
                see(body);
            }
            Node::Try(parts) => {
                see(&parts.body);
                parts.catch.iter().for_each(|catch| see(&catch.1));
                parts.other.iter().chain(&parts.last).for_each(see);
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
            return Expr { node: Node::Constant, line, end, height: 1 };
        }
        Expr { node, line, end, height: below + 1 }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(op: &[u8], left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        let op = op.strip_prefix(b".").filter(|op| *op != b"." && !op.is_empty()).map_or((op, false), |op| (op, true));
        match op {
            (b"=", dotted) => Expr::new(Node::Assign(Box::new(left), Box::new(right), dotted), line, end),
            (b"|>", _) => Expr::new(Node::Pipe(Box::new(left), Box::new(right)), line, end),
            (b"==" | b"===" | b"!=" | b"!==" | b"<=" | b">=" | b":=", _) => Expr::merge(left, right),
            ([.., b'='], _) => Expr::new(Node::Assign(Box::new(left), Box::new(right), true), line, end),
            _ => Expr::merge(left, right),
        }
    }

    fn merge(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Merge(items) => Expr::join(items, left.height, right, line, Node::Merge),
            node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line, end),
        }
    }

    /// `left, right`: a tuple of any length. Parentheses inside it change what
    /// it holds, not what it names.
    pub(crate) fn comma(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Tuple(items) => Expr::join(items, left.height, right, line, Node::Tuple),
            node => Expr::new(Node::Tuple(vec![Expr { node, ..left }, right]), line, end),
        }
    }

    fn join(mut items: Vec<Expr>, height: u32, right: Expr, line: u32, make: fn(Vec<Expr>) -> Node) -> Expr {
        if right.height >= MAX_DEPTH {
            return Expr { node: make(items), line, end: right.end, height };
        }
        let (end, height) = (right.end, height.max(right.height + 1));
        items.push(right);
        Expr { node: make(items), line, end, height }
    }

    /// What one target of a `for` runs over. `i in xs` reads as an operator and
    /// `i = xs` as two expressions.
    pub(crate) fn iteration(target: Expr, over: Option<Expr>) -> (Expr, Expr) {
        let nothing = Expr { node: Node::Constant, line: target.line, end: target.end, height: 1 };
        match (over, target.node) {
            (Some(over), node) => (Expr { node, ..nothing }, over),
            (None, Node::Merge(mut sides)) if !sides.is_empty() => {
                let first = sides.remove(0);
                (first, Expr::new(Node::Merge(sides), nothing.line, nothing.end))
            }
            (None, node) => (Expr { node, ..nothing }, nothing),
        }
    }

    /// `callee(args)`. A macro is written with parentheses or without.
    pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
        let line = callee.line;
        match callee.node {
            Node::Macro(name, given) if given.is_empty() => Expr::new(Node::Macro(name, args), line, end),
            node => Expr::new(Node::Call(Box::new(Expr { node, ..callee }), args), line, end),
        }
    }

    /// `base.field`, where the field may be a macro: `Base.@time f()`.
    pub(crate) fn member(base: Expr, field: Expr) -> Expr {
        let (line, end, at) = (base.line, field.end, field.line);
        let node = match field.node {
            Node::Name(name) | Node::Operator(name) => Node::Member(Box::new(base), name, at),
            Node::Macro(name, args) => {
                Node::Macro(base.path().map_or(name.clone(), |path| format!("{path}.{name}")), args)
            }
            // `a.$name`, `a.:($name)`: the field is not known.
            node => {
                let field = Expr { node, line: at, end, height: field.height };
                match field.name() {
                    Some(name) => Node::Member(Box::new(base), name, at),
                    None => Node::Index(Box::new(base), vec![field]),
                }
            }
        };
        Expr::new(node, line, end)
    }

    /// Without the parentheses around one thing.
    pub(crate) fn bare(&self) -> &Expr {
        match &self.node {
            Node::Tuple(items) if items.len() == 1 => items[0].bare(),
            _ => self,
        }
    }

    /// Borrowed name when `self` is a plain identifier or operator.
    #[inline]
    pub(crate) fn name_str(&self) -> Option<&str> {
        match &self.bare().node {
            Node::Name(name) | Node::Operator(name) => Some(name.as_str()),
            _ => None,
        }
    }

    /// The name a definition is given: `f`, `==`, or `$f` where code writes it.
    pub(crate) fn name(&self) -> Option<String> {
        match &self.bare().node {
            Node::Name(name) | Node::Operator(name) => Some(name.clone()),
            Node::Interpolated(inner) => inner.path().map(|path| format!("${path}")),
            _ => None,
        }
    }

    /// The name an import takes: `f`, `+`, `@m`, also under parentheses.
    fn imported(&self) -> Option<String> {
        match &self.bare().node {
            Node::Macro(name, _) => Some(name.clone()),
            _ => self.name(),
        }
    }

    /// True when `self` is a dotted identifier path (`a` or `a.b.c`).
    #[inline]
    pub(crate) fn has_path(&self) -> bool {
        match &self.bare().node {
            Node::Name(_) => true,
            Node::Member(base, _, _) => base.has_path(),
            _ => false,
        }
    }

    /// True when `self` is `include` or `<path>.include`, without allocating.
    #[inline]
    pub(crate) fn is_include_path(&self) -> bool {
        match &self.bare().node {
            Node::Name(name) => name == "include",
            Node::Member(base, field, _) => field == "include" && base.has_path(),
            _ => false,
        }
    }

    fn path_len(&self) -> Option<usize> {
        match &self.bare().node {
            Node::Name(name) => Some(name.len()),
            Node::Member(base, field, _) => Some(base.path_len()? + 1 + field.len()),
            _ => None,
        }
    }

    fn push_path(&self, out: &mut String) {
        match &self.bare().node {
            Node::Name(name) => out.push_str(name),
            Node::Member(base, field, _) => {
                base.push_path(out);
                out.push('.');
                out.push_str(field);
            }
            _ => {}
        }
    }

    /// `a`, `a.b`: the dotted path the other languages write.
    pub(crate) fn path(&self) -> Option<String> {
        let len = self.path_len()?;
        let mut out = String::with_capacity(len);
        self.push_path(&mut out);
        Some(out)
    }
}

/// What a signature defines.
pub(crate) struct Definition<'e> {
    /// The type or the module it is written with: the `Base` of `Base.show`.
    pub owner: Option<String>,
    pub name: String,
    /// The callable receiver parameter of `(f::Type)(args...)`, when named.
    pub receiver: Option<&'e Expr>,
    pub params: &'e [Expr],
}

/// The signature without the type it returns and the bounds of its types.
pub(crate) fn signature(expr: &Expr) -> &Expr {
    match &expr.node {
        Node::Where(inner) | Node::Typed(Some(inner), _) => signature(inner),
        _ => expr,
    }
}

/// What the call `callee(params)` names where it is defined.
pub(crate) fn definition<'e>(callee: &'e Expr, params: &'e [Expr]) -> Option<Definition<'e>> {
    let callee = callee.bare();
    let (owner, name, receiver) = match &callee.node {
        Node::Curly(base, _) | Node::Where(base) => return definition(base, params),
        Node::Member(base, field, _) => (Some(base.path()?), field.clone(), None),
        // `(f::Filter)(x)`: what a value of that type does when it is called.
        Node::Typed(recv, of) => (None, format!("(::{})", head(of)?), recv.as_deref()),
        _ => (None, callee.name()?, None),
    };
    Some(Definition { owner, name, receiver, params })
}

/// The name of a type without its parameters.
pub(crate) fn head(of: &Expr) -> Option<String> {
    match &of.node {
        Node::Curly(base, _) | Node::Where(base) => head(base),
        Node::Call(callee, args) if args.len() == 1 && callee.name_str() == Some("typeof") => {
            Some(format!("typeof({})", head(&args[0])?))
        }
        _ => of.path().or_else(|| of.name()),
    }
}

/// The names a parameter or a target declares.
pub(crate) fn declared(expr: &Expr, names: &mut Vec<String>) {
    match &expr.node {
        Node::Name(name) => names.push(name.clone()),
        Node::Typed(Some(inner), _) | Node::Assign(inner, ..) => declared(inner, names),
        Node::Tuple(items) => items.iter().for_each(|item| declared(item, names)),
        // `@nospecialize(x)`
        Node::Macro(_, args) => args.iter().for_each(|arg| declared(arg, names)),
        _ => {}
    }
}

/// What a name is worth: `a`, `:a` and `var"a b"` spell one, `+` is an operator.
pub(crate) fn named(text: &[u8]) -> Node {
    let name = text.strip_prefix(b":").filter(|rest| !rest.is_empty()).unwrap_or(text);
    if let Some(&first) = name.first() {
        if matches!(first, b'a'..=b'z' | b'A'..=b'Z' | b'_') {
            let name = if first == b'v' {
                name.strip_prefix(b"var\"").and_then(|rest| rest.strip_suffix(b"\"")).unwrap_or(name)
            } else {
                name
            };
            return Node::Name(String::from_utf8_lossy(name).into_owned());
        }
    }
    if operator(name, 0).is_some() || spelled(name).is_some() || name == b":" {
        return Node::Operator(String::from_utf8_lossy(name).into_owned());
    }
    let name = name.strip_prefix(b"var\"").and_then(|rest| rest.strip_suffix(b"\"")).unwrap_or(name);
    Node::Name(String::from_utf8_lossy(name).into_owned())
}

/// What a string says, without its quotes.
pub(crate) fn unquoted(text: &[u8]) -> Node {
    let inner = text.strip_prefix(b"\"").and_then(|rest| rest.strip_suffix(b"\"")).unwrap_or_default();
    Node::Text(String::from_utf8_lossy(inner).into_owned())
}
