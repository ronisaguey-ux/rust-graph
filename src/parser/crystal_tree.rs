//! The tree both readers of Crystal and of Ruby build: `src/parser/crystal.rs`
//! from tokens and `src/deep_facts/crystal.rs` from the CST. What it records is
//! in `crystal_record.rs`.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, a symbol, `nil`, a type that is only declared: names nothing.
    Constant,
    Text(String),
    /// `:name` in Ruby, where it may name a method.
    Symbol(String),
    /// `&:name`, and the `:name` of `{"key" => :name}`: a method when there is
    /// one of that name.
    Refer(String),
    /// `a`, `A`, and `A.B` for `A::B`.
    Name(String),
    /// `@a`, `@@a`
    Field(String),
    /// A name a macro writes, `get_{{name}}`, and the code in it.
    Written(String, Vec<Expr>),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// What commas hold together outside a bracket.
    Sequence(Vec<Expr>),
    /// `a.b`, and the line of `b`. The value at hand is a `Constant`.
    Member(Box<Expr>, String, u32),
    Call(Box<Expr>, Vec<Expr>),
    /// `name: value`
    Label(String, Box<Expr>),
    /// `f(x) { |a| b }`: the call, the parameters and the body.
    Block(Box<Expr>, Vec<Expr>, Box<Expr>),
    Index(Box<Expr>, Vec<Expr>),
    /// `x : T`: a declaration names `x` and records its unambiguous type name, if any.
    Typed(Box<Expr>, Option<String>),
    /// The target and the value, and whether the target is also read.
    Assign(Box<Expr>, Box<Expr>, bool),
    /// `->(x : T) { x }`
    Proc(Vec<Expr>, Box<Expr>),
    /// `def f(x) ... end`, or a `fun` of a C library: the signature and the body.
    Method(Box<Expr>, Box<Expr>),
    /// `macro f(x) ... end`
    Macro(Box<Expr>, Box<Expr>),
    /// `class A < B ... end` and what else holds members.
    Type(Box<Expr>, Box<Expr>),
    /// The arms of an `if` or a `case`. The last may have no test.
    Branch(Vec<(Option<Expr>, Expr)>),
    /// The test and the body.
    While(Box<Expr>, Box<Expr>),
    Try(Box<Try>),
    Body(Vec<Expr>),
    /// `{% ... %}`
    Tag(Control, Vec<Expr>),
    /// `{% if a %} 1 {% else %} 2 {% end %}` where a value stands.
    Choice(Vec<Expr>),
    Return(Option<Box<Expr>>),
    Require(String),
}

/// What a macro tag does to the ones around it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Control {
    Open,
    /// `{% elsif a %}`
    Middle,
    Else,
    End,
    Nothing,
}

impl Control {
    pub(crate) fn of(word: &[u8]) -> Control {
        match word {
            b"" => Control::Nothing,
            b"elsif" => Control::Middle,
            b"else" => Control::Else,
            b"end" => Control::End,
            _ => Control::Open,
        }
    }
}

pub(crate) struct Try {
    pub body: Expr,
    /// The name the error gets, and the handler.
    pub handlers: Vec<(Option<String>, Expr)>,
    pub other: Option<Expr>,
    pub last: Option<Expr>,
}

impl Node {
    pub(crate) fn each(&self, see: &mut dyn FnMut(&Expr)) {
        match self {
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Field(_) | Node::Require(_) | Node::Return(None) => {}
            Node::Symbol(_) | Node::Refer(_) => {}
            Node::Written(_, items) | Node::Merge(items) | Node::Sequence(items) | Node::Body(items) => items.iter().for_each(see),
            Node::Tag(_, items) | Node::Choice(items) => items.iter().for_each(see),
            Node::Member(inner, ..) | Node::Label(_, inner) | Node::Typed(inner, _) | Node::Return(Some(inner)) => see(inner),
            Node::Call(base, items) | Node::Index(base, items) => {
                see(base);
                items.iter().for_each(see);
            }
            Node::Block(call, params, body) => {
                see(call);
                params.iter().for_each(&mut *see);
                see(body);
            }
            Node::Proc(params, body) => {
                params.iter().for_each(&mut *see);
                see(body);
            }
            Node::Assign(left, right, _) | Node::Method(left, right) | Node::Macro(left, right) => {
                see(left);
                see(right);
            }
            Node::Type(left, right) | Node::While(left, right) => {
                see(left);
                see(right);
            }
            Node::Branch(arms) => arms.iter().for_each(|(test, arm)| {
                test.iter().for_each(&mut *see);
                see(arm);
            }),
            Node::Try(parts) => {
                see(&parts.body);
                parts.handlers.iter().for_each(|(_, handler)| see(handler));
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
            return Expr::nothing(line, end);
        }
        Expr { node, line, end, height: below + 1 }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(op: &[u8], left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match (op, left.node) {
            (b"=>", node) => Expr::merge(Expr { node, ..left }, right.referring()),
            (b"->" | b"<=" | b">=" | b"==" | b"!=" | b"===", node) => Expr::merge(Expr { node, ..left }, right),
            // `a && b = c` assigns to `b`.
            ([.., b'='], Node::Merge(mut sides)) if sides.len() > 1 => {
                let target = sides.pop().unwrap_or_else(|| Expr::nothing(line, line));
                let assigned = Expr::infix(op, target, right);
                Expr::join(sides, left.height, assigned, line, Node::Merge)
            }
            ([.., b'='], node) => {
                Expr::new(Node::Assign(Box::new(Expr { node, ..left }), Box::new(right), op != b"="), line, end)
            }
            (_, node) => Expr::merge(Expr { node, ..left }, right),
        }
    }

    pub(crate) fn merge(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Merge(items) => Expr::join(items, left.height, right, line, Node::Merge),
            node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line, end),
        }
    }

    /// `left, right` outside a bracket.
    pub(crate) fn comma(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Sequence(items) => Expr::join(items, left.height, right, line, Node::Sequence),
            node => Expr::new(Node::Sequence(vec![Expr { node, ..left }, right]), line, end),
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

    /// `base.field`, or `base::field` when `path` is set.
    pub(crate) fn member(base: Expr, field: Expr, path: bool) -> Expr {
        let (line, end, at) = (base.line, field.end, field.line);
        let node = match (field.node, &base.node) {
            (Node::Name(name), Node::Name(before)) if path && !name.starts_with(|first: char| first.is_lowercase()) => Node::Name(format!("{before}.{name}")),
            (Node::Name(name) | Node::Field(name), _) => Node::Member(Box::new(base), name, at),
            // `a.{{name}}`, `&.[0]`: what is named is not known.
            (node, _) => Node::Index(Box::new(base), vec![Expr { node, line: at, end, height: field.height }]),
        };
        Expr::new(node, line, end)
    }

    /// What a value and the first of its brackets make: `f(x)`.
    pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
        let line = callee.line;
        Expr::new(Node::Call(Box::new(callee), args), line, end)
    }

    /// What touches a name that code writes goes on with it: `{{a}}_{{b}}`.
    pub(crate) fn glued(left: Expr, text: &str, mut more: Vec<Expr>, end: u32) -> Expr {
        let line = left.line;
        let node = match left.node {
            Node::Written(name, mut items) => {
                let height = more.iter().map(|part| part.height + 1).fold(left.height, u32::max);
                items.append(&mut more);
                return Expr { node: Node::Written(name + text, items), line, end, height };
            }
            node => {
                more.insert(0, Expr { node, ..left });
                Node::Merge(more)
            }
        };
        Expr::new(node, line, end)
    }

    /// `{{name}}: value`
    pub(crate) fn named(left: Expr, value: Expr) -> Expr {
        let (line, end) = (left.line, value.end);
        match left.node {
            Node::Written(name, _) => Expr::new(Node::Label(name, Box::new(value)), line, end),
            node => Expr::merge(Expr { node, ..left }, value),
        }
    }

    /// A `:name` that stands for the method.
    fn referring(self) -> Expr {
        match self.node {
            Node::Symbol(name) => Expr { node: Node::Refer(name), ..self },
            node => Expr { node, ..self },
        }
    }

    /// `op inner`
    pub(crate) fn prefixed(op: &[u8], inner: Expr) -> Node {
        match op {
            b"&" => Node::Merge(vec![inner.referring()]),
            // `in ^limit` compares with a variable and binds none.
            b"^" => Node::Constant,
            _ => Node::Merge(vec![inner]),
        }
    }

    /// `alias name of`
    pub(crate) fn alias(name: Expr, of: Expr) -> Node {
        let line = name.line;
        let symbol = |name: Expr| match name.node {
            Node::Name(text) => Expr { node: Node::Symbol(text), ..name },
            node => Expr { node, ..name },
        };
        let method = Expr::new(Node::Name("alias_method".to_string()), line, line);
        Node::Call(Box::new(method), vec![symbol(name), symbol(of)])
    }

    /// `class A ... end`. `class << self` only goes on with the type around it.
    pub(crate) fn opened(of: Expr, body: Expr) -> Node {
        match &of.node {
            Node::Merge(sides) if sides.len() == 1 => body.node,
            _ => Node::Type(Box::new(of), Box::new(body)),
        }
    }

    /// `for target in list ... end`
    pub(crate) fn walked(target: Expr, list: Expr, body: Expr) -> Node {
        let (line, end) = (target.line, list.end);
        let bound = Expr::new(Node::Assign(Box::new(target), Box::new(list), false), line, end);
        let test = Expr::nothing(line, line);
        let end = body.end;
        Node::Body(vec![bound, Expr::new(Node::While(Box::new(test), Box::new(body)), line, end)])
    }

    /// The test of `in pattern if guard`: it stores into the names it holds.
    pub(crate) fn pattern(self) -> Expr {
        let (line, end) = (self.line, self.end);
        let (inner, guard) = match self.node {
            Node::Branch(mut arms) if arms.len() == 1 => {
                let (guard, inner) = arms.remove(0);
                (inner, guard)
            }
            node => (Expr { node, ..self }, None),
        };
        let mut names = Vec::new();
        bound(&inner, &mut names);
        let names = names.into_iter().map(|name| Expr::new(Node::Name(name), line, end)).collect();
        let target = Expr::new(Node::Sequence(names), line, end);
        let stored = Node::Assign(Box::new(target), Box::new(Expr::nothing(line, line)), false);
        let guard = guard.unwrap_or_else(|| Expr::nothing(line, line));
        Expr::new(Node::Body(vec![Expr::new(stored, line, end), guard]), line, end)
    }

    /// The name the error gets in `rescue error : Type`.
    pub(crate) fn rescued(&self) -> Option<String> {
        let mut names = Vec::new();
        declared(self, &mut names);
        names.into_iter().next()
    }

    /// `call do |params| ... end`. The block belongs to the last thing called.
    pub(crate) fn block(call: Expr, params: Vec<Expr>, body: Expr, end: u32) -> Expr {
        let line = call.line;
        let node = match call.node {
            Node::Merge(mut sides) if sides.len() > 1 => {
                let last = sides.pop().unwrap_or_else(|| Expr::nothing(line, line));
                sides.push(Expr::block(last, params, body, end));
                Node::Merge(sides)
            }
            Node::Label(name, value) => Node::Label(name, Box::new(Expr::block(*value, params, body, end))),
            node @ (Node::Name(_) | Node::Member(..)) => {
                let called = Expr::call(Expr { node, ..call }, Vec::new(), call.end);
                Node::Block(Box::new(called), params, Box::new(body))
            }
            node => Node::Block(Box::new(Expr { node, ..call }), params, Box::new(body)),
        };
        Expr::new(node, line, end)
    }

    /// `body if test`, `body while test`, `body rescue test`.
    pub(crate) fn modified(body: Expr, word: &[u8], test: Expr) -> Expr {
        let (line, end) = (body.line, test.end);
        let node = match word {
            b"if" | b"unless" => Node::Branch(vec![(Some(test), body)]),
            b"while" | b"until" => Node::While(Box::new(test), Box::new(body)),
            b"rescue" => Node::Try(Box::new(Try { body, handlers: vec![(None, test)], other: None, last: None })),
            _ => Node::Try(Box::new(Try { body, handlers: Vec::new(), other: None, last: Some(test) })),
        };
        Expr::new(node, line, end)
    }

    /// `(a)`, `(a; b)`: one thing, or the statements that end in a value.
    pub(crate) fn group(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
        match items.len() {
            1 => items.remove(0),
            _ => Expr::new(Node::Body(items), line, end),
        }
    }

    /// True for the name of a type: `Foo`, `Foo::Bar`.
    pub(crate) fn is_type(&self) -> bool {
        match &self.node {
            Node::Name(name) => {
                let last = name.rsplit('.').next().unwrap_or(name);
                last.trim_start_matches('_').starts_with(|first: char| first.is_ascii_uppercase())
            },
            _ => false,
        }
    }

    /// `a`, `a.b`, and `A.b` for `A(T).b`: the dotted path the other languages
    /// write.
    pub(crate) fn path(&self) -> Option<String> {
        match &self.node {
            Node::Name(name) => Some(name.clone()),
            Node::Field(name) => Some(format!("self.{name}")),
            Node::Member(base, field, _) => Some(format!("{}.{field}", base.path()?)),
            Node::Call(callee, _) if callee.is_type() => callee.path(),
            _ => None,
        }
    }

    /// The first name of a path: the `a` of `a.b.c`.
    pub(crate) fn root(&self) -> Option<&str> {
        match &self.node {
            Node::Name(name) => Some(name),
            Node::Member(base, ..) => base.root(),
            _ => None,
        }
    }
}

/// What a signature defines.
pub(crate) struct Definition<'e> {
    /// The type it is written with: the `Foo` of `def Foo.new`.
    pub owner: Option<String>,
    pub name: String,
    pub params: &'e [Expr],
}

/// `f(x) : T`, `self.f`, and the `f = c_name(x) : T` of a C library.
pub(crate) fn definition(signature: &Expr) -> Option<Definition<'_>> {
    match &signature.node {
        Node::Typed(inner, _) => definition(inner),
        Node::Call(callee, params) => Some(Definition { params, ..definition(callee)? }),
        Node::Assign(name, of, _) => {
            let params = definition(of).map_or(&[][..], |of| of.params);
            Some(Definition { params, ..definition(name)? })
        }
        Node::Name(name) | Node::Written(name, _) => Some(Definition { owner: None, name: name.clone(), params: &[] }),
        Node::Text(_) => Some(Definition { owner: None, name: String::new(), params: &[] }),
        Node::Member(base, name, _) => {
            let owner = base.path().filter(|owner| owner != "self");
            Some(Definition { owner: owner.as_deref().map(last), name: name.clone(), params: &[] })
        }
        // `def self.{{name}}`
        Node::Index(_, field) => definition(field.first()?),
        _ => None,
    }
}

/// The name of a type without its namespace and its parameters.
pub(crate) fn head(of: &Expr) -> Option<String> {
    match &of.node {
        Node::Call(callee, _) => head(callee),
        Node::Typed(inner, _) => head(inner),
        Node::Written(name, _) => Some(name.clone()),
        _ => of.path().as_deref().map(last),
    }
}

/// The unambiguous type name of a Crystal type restriction (`Foo`, `Mod::Foo`,
/// `Foo(T)`, `Foo?`, `Foo | Nil`). Returns `None` for multi-type unions,
/// procs, tuples, or non-types.
pub(crate) fn type_name(of: &Expr) -> Option<String> {
    let inner = match &of.node {
        Node::Block(call, ..) => &**call,
        _ => of,
    };
    if let Node::Merge(sides) = &inner.node {
        let mut found: Option<String> = None;
        for side in sides {
            if matches!(&side.node, Node::Name(n) if n == "Nil") {
                continue;
            }
            let name = type_name(side)?;
            if found.as_ref().is_some_and(|prev| prev != &name) {
                return None;
            }
            found = Some(name);
        }
        return found;
    }
    let candidate = match &inner.node {
        Node::Call(callee, _) if callee.is_type() => head(callee),
        _ if inner.is_type() => head(inner),
        _ => None,
    }?;
    let trimmed = candidate.trim_end_matches(['?', '*']);
    trimmed.starts_with(|c: char| c.is_ascii_uppercase()).then(|| trimmed.to_string())
}

fn last(path: &str) -> String {
    path.rsplit('.').next().unwrap_or(path).to_string()
}

/// The names a pattern binds: `[first, *rest]`, `{name:, age: Integer => age}`.
fn bound(expr: &Expr, names: &mut Vec<String>) {
    match &expr.node {
        Node::Name(name) if name != "_" && !expr.is_type() => names.push(name.clone()),
        Node::Member(..) => {}
        node => node.each(&mut |inner| bound(inner, names)),
    }
}

/// The names a parameter declares: `unit:` and `scale: 2` are Ruby's.
pub(crate) fn parameter(expr: &Expr, names: &mut Vec<String>) {
    match &expr.node {
        Node::Label(name, _) => names.push(name.clone()),
        _ => declared(expr, names),
    }
}

/// The names a parameter or a target declares. A constant there is a type.
pub(crate) fn declared(expr: &Expr, names: &mut Vec<String>) {
    match &expr.node {
        Node::Name(name) if name != "_" && !expr.is_type() => names.push(name.clone()),
        Node::Field(name) => names.push(name.clone()),
        Node::Typed(inner, _) | Node::Assign(inner, ..) => declared(inner, names),
        Node::Merge(items) | Node::Sequence(items) | Node::Body(items) => items.iter().for_each(|item| declared(item, names)),
        // `def move(to place)`: callers say `to`, the method says `place`.
        Node::Call(_, args) => args.iter().for_each(|arg| declared(arg, names)),
        _ => {}
    }
}

/// What a string says, without its quotes.
pub(crate) fn unquoted(text: &[u8]) -> Node {
    let quoted = |quote: &[u8]| text.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote));
    let inner = quoted(b"\"").or_else(|| quoted(b"'")).unwrap_or_default();
    Node::Text(String::from_utf8_lossy(inner).into_owned())
}

/// The name in `:name`, `:"name"`.
pub(crate) fn symbol(text: &[u8]) -> Node {
    let name = text.strip_prefix(b":").unwrap_or(text);
    match unquoted(name) {
        Node::Text(name) if !name.is_empty() => Node::Symbol(name),
        _ => Node::Symbol(String::from_utf8_lossy(name).into_owned()),
    }
}

/// `name:` with no value after it: what is named so is meant.
pub(crate) fn omitted(text: &[u8], line: u32) -> Node {
    let name = label(text);
    Node::Label(name.clone(), Box::new(Expr::new(Node::Name(name), line, line)))
}

/// The name of `name:` or `"name":`.
pub(crate) fn label(text: &[u8]) -> String {
    let name = text.strip_suffix(b":").unwrap_or(text);
    match unquoted(name) {
        Node::Text(name) if !name.is_empty() => name,
        _ => String::from_utf8_lossy(name).into_owned(),
    }
}

/// `@a` and `@@a` without the `@`.
pub(crate) fn field(text: &[u8]) -> Node {
    let name = String::from_utf8_lossy(text);
    Node::Field(name.trim_start_matches('@').to_string())
}

/// How a name that code writes is spelled: `{{name}}_id` for `{{name.id}}_id`.
pub(crate) fn hole(items: &[Expr]) -> String {
    let path = items.first().and_then(Expr::path).unwrap_or_default();
    format!("{{{{{}}}}}", path.split('.').next().unwrap_or_default())
}
