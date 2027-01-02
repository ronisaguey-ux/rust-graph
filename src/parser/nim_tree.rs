//! The tree both readers of Nim build: `src/parser/nim.rs` from tokens and
//! `src/deep_facts/nim.rs` from the CST. What it records is in `nim_record.rs`.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    /// The last line it stands on.
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A number, `nil`, a type: names nothing.
    Constant,
    Text(String),
    Name(String),
    /// The sides of an operator that only combines them.
    Merge(Vec<Expr>),
    /// `(a, b)`, `[a, b]`, and what commas hold together outside a bracket.
    List(Vec<Expr>),
    /// `{a, b}`, `{a: b}`
    Table(Vec<Expr>),
    /// `a.b`, and the line of `b`.
    Member(Box<Expr>, String, u32),
    Call(Box<Expr>, Vec<Expr>),
    /// `f(x): ...`, `f(x) do (y): ...`: the call, the parameters and the body.
    Block(Box<Expr>, Vec<Expr>, Box<Expr>),
    Index(Box<Expr>, Vec<Expr>),
    /// `a: b`: a type, a named argument or an entry of a table.
    Pair(Box<Expr>, Box<Expr>),
    /// The target and the value, and whether the target is also read.
    Assign(Box<Expr>, Box<Expr>, bool),
    /// `a*`, a name that other modules can use.
    Exported(Box<Expr>),
    /// `a as b`
    Alias(Box<Expr>, Box<Expr>),
    /// `a / b`: a quotient, or the path of a module.
    Slash(Box<Expr>, Box<Expr>),
    Routine(Box<Routine>),
    /// The lines of a `type` section.
    Types(Vec<Expr>),
    /// `object of A`
    Object(Option<Box<Expr>>),
    /// The statements of a body.
    Body(Vec<Expr>),
    /// The condition of each arm, and the arm; `else` has none.
    Branch(Vec<(Option<Expr>, Expr)>),
    While(Box<Expr>, Box<Expr>),
    Try(Box<Try>),
    Return(Option<Box<Expr>>),
    Import(Vec<Module>),
    /// `export a, b.c`
    Export(Vec<Expr>),
}

/// `proc f(a: int): int = a`, its type and a procedure without a name.
#[derive(Default)]
pub(crate) struct Routine {
    pub name: Option<String>,
    /// Other modules can use it: `proc f*`.
    pub exported: bool,
    pub params: Vec<Expr>,
    /// It declares what it results in.
    pub returns: bool,
    pub body: Option<Expr>,
}

pub(crate) struct Try {
    pub body: Expr,
    /// The name the error gets, and the handler.
    pub handlers: Vec<(Option<String>, Expr)>,
    pub last: Option<Expr>,
}

/// How the names of a module are reached.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Bound {
    /// Through the module or by the one name imported.
    #[default]
    Named,
    /// Also by their own names: `import a`.
    Open,
    /// As if they were written here: `include a`.
    Included,
}

#[derive(Clone, Default)]
pub(crate) struct Module {
    pub path: String,
    pub alias: String,
    /// The one thing imported from the module.
    pub name: String,
    pub kind: Bound,
}

impl Node {
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        match self {
            Node::Constant | Node::Text(_) | Node::Name(_) | Node::Import(_) | Node::Return(None) | Node::Object(None) => {}
            Node::Merge(items) | Node::List(items) | Node::Table(items) | Node::Types(items) => items.iter().for_each(see),
            Node::Body(items) | Node::Export(items) => {
                items.iter().for_each(see);
            }
            Node::Member(inner, ..) | Node::Return(Some(inner)) | Node::Object(Some(inner)) | Node::Exported(inner) => see(inner),
            Node::Call(base, items) | Node::Index(base, items) => {
                see(base);
                items.iter().for_each(see);
            }
            Node::Block(call, params, body) => {
                see(call);
                params.iter().for_each(&mut *see);
                see(body);
            }
            Node::Pair(left, right) | Node::Assign(left, right, _) | Node::Alias(left, right) => {
                see(left);
                see(right);
            }
            Node::Slash(left, right) | Node::While(left, right) => {
                see(left);
                see(right);
            }
            Node::Routine(routine) => routine.params.iter().chain(&routine.body).for_each(see),
            Node::Branch(arms) => arms.iter().for_each(|(test, arm)| {
                test.iter().for_each(&mut *see);
                see(arm);
            }),
            Node::Try(parts) => {
                see(&parts.body);
                parts.handlers.iter().map(|(_, handler)| handler).chain(&parts.last).for_each(see);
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

    pub(crate) fn body(items: Vec<Expr>, line: u32, end: u32) -> Expr {
        Expr::new(Node::Body(items), line, end)
    }

    /// `left op right`. An operator chain of any length stays one level deep.
    pub(crate) fn infix(op: &[u8], left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        let node = match op {
            // What stands after them is a type.
            b"is" | b"isnot" | b"of" => return Expr { end, ..left },
            b"->" => Node::Constant,
            b"as" => Node::Alias(Box::new(left), Box::new(right)),
            b"/" => Node::Slash(Box::new(left), Box::new(right)),
            b"=>" => Node::Routine(Box::new(Routine { params: left.items(), returns: true, body: Some(right), ..Routine::default() })),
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

    /// `left = right`, `left += right`
    pub(crate) fn assign(op: &[u8], left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Assign(Box::new(left), Box::new(right), op != b"="), line, end)
    }

    /// `op inner`. An operator before a value leaves what it names the same;
    /// `../a` is the path of a module.
    pub(crate) fn prefixed(op: &[u8], inner: Expr, line: u32) -> Expr {
        let end = inner.end;
        match op.strip_suffix(b"/") {
            Some(up) if up.starts_with(b".") => {
                let up = Expr::new(Node::Text(String::from_utf8_lossy(up).into_owned()), line, line);
                Expr::new(Node::Slash(Box::new(up), Box::new(inner)), line, end)
            }
            _ => Expr { line, ..inner },
        }
    }

    pub(crate) fn pair(left: Expr, right: Expr) -> Expr {
        let (line, end) = (left.line, right.end);
        Expr::new(Node::Pair(Box::new(left), Box::new(right)), line, end)
    }

    pub(crate) fn member(base: Expr, name: String, at: u32) -> Expr {
        let line = base.line;
        Expr::new(Node::Member(Box::new(base), name, at), line, at)
    }

    /// `f(x)`. `f[T](x)` calls `f`.
    pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
        let line = callee.line;
        let callee = match callee.node {
            Node::Index(base, _) if base.path().is_some() => *base,
            node => Expr { node, ..callee },
        };
        Expr::new(Node::Call(Box::new(callee), args), line, end)
    }

    /// `call: body`, `call do (params): body`. A body that a pragma is about is
    /// only a body, and the examples of a `runnableExamples` do not run.
    pub(crate) fn block(call: Expr, params: Vec<Expr>, body: Expr, end: u32) -> Expr {
        let line = call.line;
        let node = match call.node {
            Node::Constant => body.node,
            _ if call.called() == Some("runnableExamples") => Node::Constant,
            node @ (Node::Name(_) | Node::Member(..)) => {
                let called = Expr::call(Expr { node, ..call }, Vec::new(), call.end);
                Node::Block(Box::new(called), params, Box::new(body))
            }
            node => Node::Block(Box::new(Expr { node, ..call }), params, Box::new(body)),
        };
        Expr::new(node, line, end)
    }

    fn called(&self) -> Option<&str> {
        match &self.node {
            Node::Name(name) => Some(name),
            Node::Call(callee, _) => callee.called(),
            _ => None,
        }
    }

    /// What commas hold together outside a bracket: `a, b: int = c` stores into
    /// all of them.
    pub(crate) fn list(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
        let Some(last) = items.pop() else { return Expr::nothing(line, end) };
        if items.is_empty() {
            return last;
        }
        let node = match last.node {
            Node::Assign(target, value, reads) => {
                items.push(*target);
                let target = Expr::new(Node::List(items), line, last.line);
                Node::Assign(Box::new(target), value, reads)
            }
            node => {
                items.push(Expr { node, ..last });
                Node::List(items)
            }
        };
        Expr::new(node, line, end)
    }

    /// `(a)`, `(a, b)`, and `(a; b)`, which results in `b`.
    pub(crate) fn group(mut items: Vec<Expr>, statements: bool, line: u32, end: u32) -> Expr {
        match items.pop() {
            Some(only) if items.is_empty() && !matches!(only.node, Node::Pair(..)) => only,
            Some(last) => {
                items.push(last);
                Expr::new(if statements { Node::Body(items) } else { Node::List(items) }, line, end)
            }
            None => Expr::nothing(line, end),
        }
    }

    /// `case of`, then its arms. A field of that name is read, not called.
    pub(crate) fn choice(of: Expr, arms: Vec<(Option<Expr>, Expr)>, line: u32, end: u32) -> Node {
        let of = Expr::new(Node::Merge(vec![of]), line, line);
        Node::Body(vec![of, Expr::new(Node::Branch(arms), line, end)])
    }

    /// `for target in list: body`
    pub(crate) fn walked(target: Expr, list: Expr, body: Expr) -> Node {
        let (line, end, last) = (target.line, list.end, body.end);
        let test = Expr::nothing(line, line);
        let bound = Expr::new(Node::Assign(Box::new(target), Box::new(list), false), line, end);
        Node::Body(vec![bound, Expr::new(Node::While(Box::new(test), Box::new(body)), line, last)])
    }

    /// The items of a list, or the one thing it is.
    pub(crate) fn items(self) -> Vec<Expr> {
        match self.node {
            Node::List(items) => items,
            Node::Constant => Vec::new(),
            node => vec![Expr { node, ..self }],
        }
    }

    /// The name the error gets in `except IOError as error`.
    pub(crate) fn rescued(&self) -> Option<String> {
        match &self.node {
            Node::Alias(_, name) => name.path(),
            Node::List(items) => items.last()?.rescued(),
            _ => None,
        }
    }

    /// `a`, `a.b`
    pub(crate) fn path(&self) -> Option<String> {
        match &self.node {
            Node::Name(name) => Some(name.clone()),
            Node::Member(..) => {
                let mut out = String::new();
                self.push_path(&mut out).then_some(out)
            }
            _ => None,
        }
    }

    fn push_path(&self, out: &mut String) -> bool {
        match &self.node {
            Node::Name(name) => {
                out.push_str(name);
                true
            }
            Node::Member(base, field, _) => {
                if !base.push_path(out) {
                    return false;
                }
                out.push('.');
                out.push_str(field);
                true
            }
            _ => false,
        }
    }

    /// The names a parameter or a target declares.
    pub(crate) fn declared(&self, names: &mut Vec<String>) {
        match &self.node {
            Node::Name(name) if name != "_" => names.push(name.clone()),
            Node::Pair(inner, _) | Node::Assign(inner, ..) | Node::Exported(inner) => inner.declared(names),
            Node::List(items) => items.iter().for_each(|item| item.declared(names)),
            _ => {}
        }
    }

    /// The names of the routines in it that have a body.
    pub(crate) fn defines(&self, names: &mut std::collections::HashSet<String>) {
        if let Node::Routine(routine) = &self.node {
            names.extend(routine.name.iter().filter(|_| routine.body.is_some()).cloned());
        }
        self.node.each(&mut |inner| inner.defines(names));
    }
}

/// `import a, b/[c, d as e]`, `include a`
pub(crate) fn imported(items: &[Expr], kind: Bound) -> Node {
    let mut found = Vec::new();
    items.iter().for_each(|item| modules(item, &mut found));
    found.iter_mut().for_each(|module| module.kind = kind);
    Node::Import(found)
}

/// `from a import b, c as d`, and `from a import nil`, after which only `a.b`
/// names something.
pub(crate) fn imported_from(module: &Expr, items: &[Expr]) -> Node {
    let mut found = Vec::new();
    modules(module, &mut found);
    let names = items.iter().filter_map(|item| match &item.node {
        Node::Alias(name, alias) => Some((name.path()?, alias.path()?)),
        _ => item.path().map(|name| (name.clone(), name)),
    });
    let only: Vec<(String, String)> = names.collect();
    let named = found.iter().flat_map(|module| only.iter().map(|(name, alias)| Module { name: name.clone(), alias: alias.clone(), ..module.clone() }));
    let named: Vec<Module> = named.collect();
    found.extend(named);
    Node::Import(found)
}

/// The modules a path names: `a`, `../a`, `"a"`, `a/[b, c]`, `a as b`.
fn modules(expr: &Expr, found: &mut Vec<Module>) {
    match &expr.node {
        Node::Text(path) => found.push(module(path.strip_suffix(".nim").unwrap_or(path))),
        Node::Name(_) | Node::Member(..) => found.extend(expr.path().map(|path| module(&path.replace('.', "/")))),
        Node::List(items) => items.iter().for_each(|item| modules(item, found)),
        Node::Alias(of, alias) => {
            let from = found.len();
            modules(of, found);
            if let Some(alias) = alias.path() {
                found[from..].iter_mut().for_each(|module| module.alias.clone_from(&alias));
            }
        }
        Node::Slash(folder, inner) => {
            let (mut folders, mut within) = (Vec::new(), Vec::new());
            modules(folder, &mut folders);
            modules(inner, &mut within);
            for folder in &folders {
                // `pkg/a` is `a` of an installed package.
                let join = |module: Module| match folder.path.as_str() {
                    "pkg" => module,
                    path => Module { path: format!("{path}/{}", module.path), ..module },
                };
                found.extend(within.iter().cloned().map(join));
            }
        }
        _ => {}
    }
}

fn module(path: &str) -> Module {
    let alias = path.rsplit('/').next().unwrap_or(path).to_string();
    Module { path: path.to_string(), alias, ..Module::default() }
}

/// A name without its backticks.
pub(crate) fn name(text: &[u8]) -> String {
    String::from_utf8_lossy(text).trim_matches('`').to_string()
}

/// What a string says, without its quotes.
pub(crate) fn unquoted(text: &[u8]) -> Node {
    let text = text.strip_prefix(b"r").or_else(|| text.strip_prefix(b"R")).unwrap_or(text);
    let quoted = |quote: &[u8]| text.strip_prefix(quote).and_then(|rest| rest.strip_suffix(quote));
    let inner = quoted(b"\"\"\"").or_else(|| quoted(b"\"")).unwrap_or_default();
    Node::Text(String::from_utf8_lossy(inner).into_owned())
}
