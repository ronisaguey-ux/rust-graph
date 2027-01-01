//! The tree both readers of Visual Basic build: `src/parser/vbnet.rs` from
//! tokens and `src/deep_facts/vbnet.rs` from the CST. What it records is in
//! `vbnet_record.rs`. Case means nothing in Visual Basic: names are in lower
//! case.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, a text, a jump: names nothing.
    Constant,
    Name(String),
    /// What the `With` around it is about: the left of `.a`.
    Subject,
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// `(a, b)`, `{a, b}`
    List(Vec<Expr>),
    /// `a.b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    /// `a(b)`: a call or an element.
    Call(Box<Expr>, Vec<Expr>),
    /// `Byte()`, `New Byte(4) {}`
    Array(Box<Expr>, Vec<Expr>),
    /// `New a(b)`; without a type for `New With {...}`.
    New(Option<Box<Expr>>, Vec<Expr>),
    /// `New a(b) With {.c = d}`, `New a From {b}`: what it makes, and the
    /// values it starts with.
    Filled(Box<Expr>, Vec<Expr>),
    /// `a As b`
    Typed(Box<Expr>, Box<Expr>),
    /// `a:=b`
    Named(Box<Expr>, Box<Expr>),
    /// The target and the value, and whether the target keeps what it had.
    Assign(Box<Expr>, Box<Expr>, bool),
    /// `Dim a, b As c = d`
    Declare(Vec<Expr>),
    /// `From a In b Where c`
    Query(Vec<Expr>),
    Routine(Box<Routine>),
    Type(Box<Type>),
    /// The statements of a body.
    Body(Vec<Expr>),
    /// The condition of each arm, and the arm; `Else` has none.
    Branch(Vec<(Option<Expr>, Expr)>),
    While(Box<Expr>, Box<Expr>),
    /// `Do ... Loop While a`
    Repeat(Box<Expr>, Box<Expr>),
    With(Box<Expr>, Box<Expr>),
    Try(Box<Try>),
    Return(Option<Box<Expr>>),
    Import(Vec<Module>),
    /// Only in a body, until the statement around it is built.
    Clause(Clause, Option<Box<Expr>>),
}

/// What divides the body of a statement or says more about a type.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Clause {
    /// `ElseIf a Then`, `Case a`
    Arm,
    /// `Else`, `Case Else`
    Else,
    Catch,
    Finally,
    /// `Inherits a`, `Implements a, b`
    Bases,
}

#[derive(Default)]
pub(crate) struct Routine {
    /// None in an expression.
    pub name: Option<String>,
    pub private: bool,
    pub params: Vec<Expr>,
    /// The declared type of what it results in.
    pub result: Option<Expr>,
    pub body: Option<Expr>,
    /// The body holds the accessors of a property or an event.
    pub property: bool,
    /// Events named in a `Handles a.b, c.d` clause.
    pub handles: Vec<Expr>,
}

pub(crate) struct Type {
    pub name: String,
    pub private: bool,
    pub is_enum: bool,
    pub is_module: bool,
    pub bases: Vec<Expr>,
    pub body: Expr,
}

pub(crate) struct Try {
    pub body: Expr,
    /// The error, and the handler.
    pub handlers: Vec<(Option<Expr>, Expr)>,
    pub last: Option<Expr>,
}

#[derive(Clone)]
pub(crate) struct Module {
    pub path: String,
    pub alias: String,
}

/// The name in a word: `[a]`, `a$`, `<a>`.
pub(crate) fn name(text: &[u8]) -> String {
    let text = text.strip_prefix(b"[").and_then(|text| text.strip_suffix(b"]")).unwrap_or(text);
    let text = match text {
        [head @ .., b'$' | b'%' | b'&' | b'!' | b'#' | b'@'] if !head.is_empty() => head,
        _ => text,
    };
    if text.eq_ignore_ascii_case(b"me") || text.eq_ignore_ascii_case(b"myclass") {
        return "self".to_string();
    }
    if text.is_ascii() {
        let mut out = String::with_capacity(text.len());
        for &b in text {
            out.push(b.to_ascii_lowercase() as char);
        }
        return out;
    }
    String::from_utf8_lossy(text).to_lowercase()
}

impl Node {
    fn max_height(&self) -> u32 {
        match self {
            Node::Constant | Node::Name(_) | Node::Subject | Node::Import(_) => 0,
            Node::Return(inner) | Node::Clause(_, inner) => inner.as_ref().map_or(0, |e| e.height),
            Node::Merge(items) | Node::List(items) | Node::Declare(items) | Node::Query(items) | Node::Body(items) => {
                items.iter().fold(0, |m, e| m.max(e.height))
            }
            Node::Member(inner, ..) => inner.height,
            Node::New(base, items) => {
                let mut m = base.as_ref().map_or(0, |e| e.height);
                for e in items {
                    m = m.max(e.height);
                }
                m
            }
            Node::Call(base, items) | Node::Array(base, items) | Node::Filled(base, items) => {
                let mut m = base.height;
                for e in items {
                    m = m.max(e.height);
                }
                m
            }
            Node::Typed(left, right)
            | Node::Named(left, right)
            | Node::Assign(left, right, _)
            | Node::While(left, right)
            | Node::Repeat(left, right)
            | Node::With(left, right) => left.height.max(right.height),
            Node::Routine(routine) => {
                let mut m = routine.result.as_ref().map_or(0, |e| e.height);
                if let Some(body) = &routine.body {
                    m = m.max(body.height);
                }
                for e in &routine.params {
                    m = m.max(e.height);
                }
                for e in &routine.handles {
                    m = m.max(e.height);
                }
                m
            }
            Node::Type(of) => {
                let mut m = of.body.height;
                for e in &of.bases {
                    m = m.max(e.height);
                }
                m
            }
            Node::Branch(arms) => {
                let mut m = 0;
                for (test, arm) in arms {
                    if let Some(t) = test {
                        m = m.max(t.height);
                    }
                    m = m.max(arm.height);
                }
                m
            }
            Node::Try(parts) => {
                let mut m = parts.body.height;
                for (error, handler) in &parts.handlers {
                    if let Some(e) = error {
                        m = m.max(e.height);
                    }
                    m = m.max(handler.height);
                }
                if let Some(last) = &parts.last {
                    m = m.max(last.height);
                }
                m
            }
        }
    }
}

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32, end: u32) -> Expr {
        let below = node.max_height();
        if below >= MAX_DEPTH {
            return Expr::nothing(line, end);
        }
        Expr { node, line, end, height: below + 1 }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    pub(crate) fn body(items: Vec<Expr>, line: u32, end: u32) -> Expr {
        Expr::new(Node::Body(items), line, end)
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        match left.node {
            Node::Merge(mut items) if right.height < MAX_DEPTH => {
                let height = left.height.max(right.height + 1);
                items.push(right);
                Expr { node: Node::Merge(items), line, end, height }
            }
            node => Expr::new(Node::Merge(vec![Expr { node, ..left }, right]), line, end),
        }
    }

    /// `op inner`: an operator before a value leaves what it names the same.
    pub(crate) fn prefixed(inner: Expr, line: u32) -> Expr {
        Expr { line, ..inner }
    }

    pub(crate) fn assign(left: Expr, right: Expr, keeps: bool) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Assign(Box::new(left), Box::new(right), keeps), line, end)
    }

    /// `a As b`. `a As New b(c)` also stores.
    pub(crate) fn typed(left: Expr, of: Expr) -> Expr {
        let (line, end) = (left.line, of.end);
        match of.made() {
            Some(class) => {
                let class = Expr::new(class, of.line, of.line);
                Expr::assign(Expr::new(Node::Typed(Box::new(left), Box::new(class)), line, line), of, false)
            }
            None => Expr::new(Node::Typed(Box::new(left), Box::new(of)), line, end),
        }
    }

    /// The type of what `New a(b)` makes.
    fn made(&self) -> Option<Node> {
        match &self.node {
            Node::New(Some(class), _) => Some(class.path().map_or(Node::Constant, Node::Name)),
            Node::New(None, _) => Some(Node::Constant),
            Node::Filled(made, _) => made.made(),
            _ => None,
        }
    }

    pub(crate) fn member(base: Expr, name: String, at: u32) -> Expr {
        let line = base.line;
        Expr::new(Node::Member(Box::new(base), name, at), line, at)
    }

    pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
        let line = callee.line;
        Expr::new(Node::Call(Box::new(callee), args), line, end)
    }

    /// `(a)`, `(a, b)`
    pub(crate) fn group(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
        match items.len() {
            1 => items.remove(0),
            _ => Expr::new(Node::List(items), line, end),
        }
    }

    /// `New a(b)`, `New a() {b}`, `New a With {.b = c}`. An array calls nothing.
    pub(crate) fn made_by(class: Option<Expr>, args: Vec<Expr>, array: bool, values: Vec<Expr>, line: u32, end: u32) -> Expr {
        if array {
            return Expr::new(Node::Merge(args.into_iter().chain(values).collect()), line, end);
        }
        let made = Expr::new(Node::New(class.map(Box::new), args), line, end);
        match values.is_empty() {
            true => made,
            false => Expr::new(Node::Filled(Box::new(made), values), line, end),
        }
    }

    /// What modifiers say about what they stand before.
    pub(crate) fn declared(modifiers: &[&[u8]], mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
        let has = |word: &[u8]| modifiers.iter().any(|modifier| modifier.eq_ignore_ascii_case(word));
        let node = match items.pop() {
            Some(Expr { node: Node::Routine(_), .. }) if has(b"delegate") => Node::Constant,
            Some(Expr { node: Node::Routine(routine), .. }) => {
                Node::Routine(Box::new(Routine { private: has(b"private"), ..*routine }))
            }
            Some(Expr { node: Node::Type(of), .. }) => Node::Type(Box::new(Type { private: has(b"private"), ..*of })),
            Some(Expr { node: node @ (Node::Declare(_) | Node::Constant), .. }) => node,
            Some(last) => {
                items.push(last);
                Node::Declare(items)
            }
            None => Node::Constant,
        };
        Expr::new(node, line, end)
    }

    /// What `Sub`, `Property`, `Event` or `Get` declares.
    pub(crate) fn routine(word: &[u8], routine: Routine, value: Option<Expr>, line: u32, end: u32) -> Expr {
        if word.eq_ignore_ascii_case(b"property") {
            Expr::property(routine, value, line, end)
        } else if word.eq_ignore_ascii_case(b"event") {
            if routine.body.is_none() {
                Expr::nothing(line, end)
            } else {
                Expr::new(Node::Routine(Box::new(Routine { property: true, ..routine })), line, end)
            }
        } else {
            Expr::new(Node::Routine(Box::new(Routine { property: false, ..routine })), line, end)
        }
    }

    /// A property is a routine when it has accessors, and else a variable.
    fn property(routine: Routine, value: Option<Expr>, line: u32, end: u32) -> Expr {
        if routine.body.is_some() {
            return Expr::new(Node::Routine(Box::new(Routine { property: true, ..routine })), line, end);
        }
        let named = Expr::new(routine.name.map_or(Node::Constant, Node::Name), line, line);
        let field = match routine.result {
            Some(of) => Expr::typed(named, of),
            None => named,
        };
        let field = match value {
            Some(value) => Expr::assign(field, value, false),
            None => field,
        };
        Expr::new(Node::Declare(vec![field]), line, end)
    }

    /// `Catch error When test`: the handler stores the error.
    pub(crate) fn caught(error: Option<Expr>, test: Option<Expr>, line: u32, end: u32) -> Expr {
        let stored = error.map(|error| {
            let nothing = Expr::nothing(error.line, error.end);
            Expr::assign(error, nothing, false)
        });
        let test = test.map(|test| {
            let (line, end) = (test.line, test.end);
            Expr::new(Node::Merge(vec![test]), line, end)
        });
        let parts = Expr::body(stored.into_iter().chain(test).collect(), line, end);
        Expr::new(Node::Clause(Clause::Catch, Some(Box::new(parts))), line, end)
    }

    /// What `Class`, `Enum` or `Namespace` declares.
    pub(crate) fn class(word: &[u8], name: String, items: Vec<Expr>, line: u32, end: u32) -> Expr {
        if word.eq_ignore_ascii_case(b"namespace") {
            return Expr::body(items, line, end);
        }
        let is_enum = word.eq_ignore_ascii_case(b"enum");
        let is_module = word.eq_ignore_ascii_case(b"module");
        let (mut bases, mut rest) = (Vec::new(), Vec::new());
        for item in items {
            match item.node {
                Node::Clause(Clause::Bases, Some(of)) => bases.append(&mut of.items()),
                _ => rest.push(item),
            }
        }
        let body = Expr::body(rest, line, end);
        Expr::new(Node::Type(Box::new(Type { name, private: false, is_enum, is_module, bases, body })), line, end)
    }

    /// The statements before the first clause, and each clause with those up to
    /// the next.
    fn divided(items: Vec<Expr>, line: u32) -> (Expr, Vec<(Clause, Option<Expr>, Expr)>) {
        let (mut first, mut parts): (Vec<Expr>, Vec<(Clause, Option<Expr>, u32, Vec<Expr>)>) = (Vec::new(), Vec::new());
        for item in items {
            match (item.node, parts.last_mut()) {
                (Node::Clause(clause, test), _) => parts.push((clause, test.map(|test| *test), item.line, Vec::new())),
                (node, Some((.., body))) => body.push(Expr { node, ..item }),
                (node, None) => first.push(Expr { node, ..item }),
            }
        }
        let ended = |items: Vec<Expr>, line: u32| {
            let end = items.last().map_or(line, |last| last.end);
            Expr::body(items, line, end)
        };
        let parts = parts.into_iter().map(|(clause, test, line, items)| (clause, test, ended(items, line)));
        let parts = parts.collect();
        (ended(first, line), parts)
    }

    /// `If test Then items`, whose items hold `ElseIf` and `Else`.
    pub(crate) fn conditional(test: Expr, items: Vec<Expr>, line: u32, end: u32) -> Expr {
        let (first, parts) = Expr::divided(items, line);
        let others = parts.into_iter().map(|(_, test, body)| (test, body));
        Expr::new(Node::Branch([(Some(test), first)].into_iter().chain(others).collect()), line, end)
    }

    /// `Select Case of`, whose items hold each `Case`. What is chosen by is
    /// read and not called.
    pub(crate) fn choice(of: Expr, items: Vec<Expr>, line: u32, end: u32) -> Expr {
        let (first, parts) = Expr::divided(items, line);
        let arms = parts.into_iter().map(|(_, test, body)| (test, body)).collect();
        let of = Expr::new(Node::Merge(vec![of]), line, line);
        Expr::body(vec![of, first, Expr::new(Node::Branch(arms), line, end)], line, end)
    }

    /// `Try items`, whose items hold `Catch` and `Finally`.
    pub(crate) fn attempt(items: Vec<Expr>, line: u32, end: u32) -> Expr {
        let (body, parts) = Expr::divided(items, line);
        let mut found = Try { body, handlers: Vec::new(), last: None };
        for (clause, error, body) in parts {
            match clause {
                Clause::Finally => found.last = Some(body),
                _ => found.handlers.push((error, body)),
            }
        }
        Expr::new(Node::Try(Box::new(found)), line, end)
    }

    /// `head`, then `inner`: `Using a`, `For a`.
    pub(crate) fn headed(head: Expr, inner: Node, line: u32, end: u32) -> Expr {
        Expr::body(vec![head, Expr::new(inner, line, end)], line, end)
    }

    /// `From a In list`: the clause stores what it goes over.
    pub(crate) fn drawn(target: Option<Expr>, list: Expr) -> Expr {
        match target {
            Some(target) => Expr::assign(target, list, false),
            None => list,
        }
    }

    /// `For a In b`, `For a = b To c`
    pub(crate) fn walked(head: Expr, body: Expr, line: u32, end: u32) -> Expr {
        let test = Expr::nothing(line, line);
        Expr::headed(head, Node::While(Box::new(test), Box::new(body)), line, end)
    }

    /// `ReDim a(b)`: what `a` held is gone unless it is preserved.
    pub(crate) fn resized(items: Vec<Expr>, preserve: bool, line: u32, end: u32) -> Expr {
        let mut found = Vec::new();
        for item in items {
            let Node::Call(array, bounds) = item.node else { continue };
            found.push(Expr::new(Node::Merge(bounds), item.line, item.end));
            if !preserve {
                found.push(Expr::assign(*array, Expr::nothing(item.line, item.end), false));
            }
        }
        Expr::body(found, line, end)
    }

    /// `AddHandler a.b, c` stores beside what is there.
    pub(crate) fn handled(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
        match (items.pop(), items.pop()) {
            (Some(handler), Some(event)) => Expr::assign(event, handler, true),
            _ => Expr::nothing(line, end),
        }
    }

    /// `Imports a.b, c = d.e`
    pub(crate) fn imported(items: &[Expr]) -> Node {
        let module = |item: &Expr| match &item.node {
            Node::Assign(alias, of, _) => Some(Module { path: of.path()?, alias: alias.path()? }),
            _ => Some(Module { path: item.path()?, alias: String::new() }),
        };
        Node::Import(items.iter().filter_map(module).collect())
    }

    /// The items of a list, or the one thing it is.
    fn items(self) -> Vec<Expr> {
        match self.node {
            Node::List(items) => items,
            _ => vec![self],
        }
    }

    /// `a`, `a.b`
    pub(crate) fn path(&self) -> Option<String> {
        match &self.node {
            Node::Name(name) => Some(name.clone()),
            Node::Member(base, field, _) => Some(format!("{}.{field}", base.path()?)),
            _ => None,
        }
    }
}
