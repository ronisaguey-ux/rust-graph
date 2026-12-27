//! What both OCaml readers make of a file, and how the pieces of a chain become
//! values. Each reader finds the pieces on its own; which operator holds more
//! tightly, what a name calls and what a pattern binds is decided here.

use super::fortran::MAX_DEPTH;

pub(crate) struct Expr {
    pub node: Node,
    pub line: u32,
    pub end: u32,
    height: u32,
}

pub(crate) enum Node {
    /// A value that names nothing: a number, a text, a bare constructor.
    Constant,
    /// `()`
    Unit,
    /// `x`, `M.x`, `x.size`
    Name(String),
    /// `(f x).size`
    Field(Box<Expr>, String),
    /// `a.(i)`
    Index(Box<Expr>, Box<Expr>),
    /// `o#run`
    Method(Box<Expr>, String),
    /// `new M.c`
    New(String),
    Apply(Box<Expr>, Vec<Arg>),
    /// Values side by side: `(a, b)`, `[a; b]`, `a + b`, `Some a`.
    Group(Vec<Expr>),
    /// `a.x <- b`, `a := b`
    Assign(Box<Expr>, Box<Expr>),
    /// `a; b`, `let x = a in b`: the last one is the value.
    Block(Vec<Expr>),
    Fun(Vec<Pattern>, Box<Expr>),
    /// `function A -> 1 | B -> 2`
    Function(Vec<Arm>),
    If(Box<Expr>, Box<Expr>, Option<Box<Expr>>),
    Match(Box<Expr>, Vec<Arm>),
    Try(Box<Expr>, Vec<Arm>),
    While(Box<Expr>, Box<Expr>),
    /// The variable, where it starts and ends, and what is done with it.
    For(Pattern, Box<Expr>, Box<Expr>),
    /// `object (self) ... end`
    Object(Option<String>, Vec<Expr>),
    /// The lines of `struct ... end` that no name stands for.
    Structure(Vec<Expr>),

    // What stands in a structure, and after a `let` in a block.
    Let(Vec<Binding>),
    Module(Box<Module>),
    /// `open M`, and `include M`, which hands on all of it.
    Open(String, bool),
    Class(Box<Class>),
    /// `external f : t = "f"`
    External(String),
    /// `val f : t`, `method virtual run : t`
    Declared(String),
    /// `method run x = ...`
    Action(Box<Binding>),
    /// `val mutable size = 0`
    Attribute(Box<Binding>),
    Inherit(Box<Expr>),
}

pub(crate) struct Arg {
    /// The `f` of `~f:x`.
    pub name: Option<String>,
    pub value: Expr,
}

pub(crate) struct Arm {
    pub pattern: Pattern,
    pub test: Option<Expr>,
    pub value: Expr,
}

#[derive(Default)]
pub(crate) struct Pattern {
    /// The `f` of `~f` and `?f:g`.
    pub label: Option<String>,
    /// The variables it binds, in order.
    pub names: Vec<String>,
    /// The first name stands for the whole value.
    pub whole: bool,
    /// `()`
    pub unit: bool,
    /// The `0` of `?(limit = 0)`.
    pub default: Option<Box<Expr>>,
    pub line: u32,
}

/// `f x y = value`, `a, b = value`
pub(crate) struct Binding {
    /// The function or the one variable that is bound.
    pub name: Option<String>,
    pub params: Vec<Pattern>,
    pub pattern: Pattern,
    pub value: Option<Expr>,
    pub line: u32,
    pub end: u32,
}

pub(crate) struct Module {
    pub name: String,
    /// `module type`
    pub kind: bool,
    pub shape: Shape,
}

/// What a module expression says.
#[derive(Default)]
pub(crate) struct Shape {
    pub items: Vec<Expr>,
    /// The module it names: the `N` of `N`, the `F` of `F (X)`.
    pub path: Option<String>,
    /// It is what a functor makes.
    pub applied: bool,
    /// The modules without a name and the values that the functor is given.
    pub given: Vec<Expr>,
}

impl Shape {
    /// `(X)`, `(struct ... end)`, `(val e)` after a functor.
    pub(crate) fn give(&mut self, given: Shape, line: u32, end: u32) {
        self.applied = true;
        self.given.extend(given.given);
        if !given.items.is_empty() {
            let module = Module { name: format!("<anonymous>@{line}"), kind: false, shape: Shape { items: given.items, ..Shape::default() } };
            self.given.push(Expr::new(Node::Module(Box::new(module)), line, end));
        }
    }
}

pub(crate) struct Class {
    pub name: String,
    pub params: Vec<Pattern>,
    pub body: Expr,
}

impl Expr {
    /// Past `MAX_DEPTH` an expression names nothing, so no reader of the tree
    /// can run out of stack.
    pub(crate) fn new(node: Node, line: u32, end: u32) -> Expr {
        let mut below = 0;
        node.each(&mut |expr| below = below.max(expr.height));
        match below >= MAX_DEPTH {
            true => Expr { node: Node::Constant, line, end, height: 1 },
            false => Expr { node, line, end, height: below + 1 },
        }
    }

    pub(crate) fn nothing(line: u32, end: u32) -> Expr {
        Expr { node: Node::Constant, line, end, height: 1 }
    }

    /// `x`, `x.size`: the path of a value that can be assigned.
    pub(crate) fn path(&self) -> Option<&str> {
        match &self.node {
            Node::Name(name) => Some(name),
            Node::Index(base, _) | Node::Field(base, _) => base.path(),
            _ => None,
        }
    }
}

impl Pattern {
    /// `A x | B x` binds one variable.
    pub(crate) fn bind(&mut self, names: impl IntoIterator<Item = String>) {
        for name in names {
            if !self.names.contains(&name) {
                self.names.push(name);
            }
        }
    }
}

impl Node {
    /// Calls `see` with each expression right below this one.
    fn each(&self, see: &mut dyn FnMut(&Expr)) {
        let pattern = |pattern: &Pattern, see: &mut dyn FnMut(&Expr)| pattern.default.iter().for_each(|value| see(value));
        let arms = |arms: &[Arm], see: &mut dyn FnMut(&Expr)| {
            for arm in arms {
                pattern(&arm.pattern, see);
                arm.test.iter().for_each(&mut *see);
                see(&arm.value);
            }
        };
        let binding = |binding: &Binding, see: &mut dyn FnMut(&Expr)| {
            binding.params.iter().for_each(|param| pattern(param, see));
            binding.value.iter().for_each(see);
        };
        match self {
            Node::Constant | Node::Unit | Node::Name(_) | Node::New(_) => {}
            Node::Open(..) | Node::External(_) | Node::Declared(_) => {}
            Node::Field(base, _) | Node::Method(base, _) | Node::Inherit(base) => see(base),
            Node::Index(left, right) | Node::Assign(left, right) | Node::While(left, right) | Node::For(_, left, right) => {
                see(left);
                see(right);
            }
            Node::Apply(head, args) => {
                see(head);
                args.iter().for_each(|arg| see(&arg.value));
            }
            Node::Group(items) | Node::Block(items) | Node::Object(_, items) | Node::Structure(items) => items.iter().for_each(see),
            Node::Fun(params, body) => {
                params.iter().for_each(|param| pattern(param, see));
                see(body);
            }
            Node::Function(list) => arms(list, see),
            Node::Match(value, list) | Node::Try(value, list) => {
                see(value);
                arms(list, see);
            }
            Node::If(test, then, other) => {
                see(test);
                see(then);
                other.iter().for_each(|other| see(other));
            }
            Node::Let(bindings) => bindings.iter().for_each(|item| binding(item, see)),
            Node::Action(item) | Node::Attribute(item) => binding(item, see),
            Node::Module(module) => module.shape.given.iter().chain(&module.shape.items).for_each(see),
            Node::Class(class) => {
                class.params.iter().for_each(|param| pattern(param, see));
                see(&class.body);
            }
        }
    }
}

/// A piece of a chain, between two `;`.
pub(crate) enum Piece {
    /// A name with a small letter, or an operator in brackets: `( + )`.
    Word(String),
    Upper(String),
    Dot,
    /// `#`, and the `##` of JavaScript objects.
    Hash,
    /// `~` or `?` before a name.
    Mark,
    /// `~f:`, `?f:`
    Label(String),
    New,
    /// `!`, `lazy`, `assert`: the value goes through them.
    Sign,
    Operator(String),
    Value(Expr),
}

pub(crate) struct Part {
    pub piece: Piece,
    pub line: u32,
    pub end: u32,
}

/// Whether an operator hands one side on to the other.
#[derive(PartialEq)]
enum Way {
    /// `x |> f`, `x >>= f`
    Right,
    /// `f @@ x`, `f <$> x`
    Left,
    /// It combines two values.
    Plain,
    /// A function of the program.
    Called,
}

fn way(operator: &str) -> Way {
    match operator {
        "|>" | "<&>" => Way::Right,
        "@@" | "<$>" | "<*>" | "<|" | "=<<" => Way::Left,
        ">>" | ">>>" => Way::Called,
        _ if operator.starts_with(">>") || operator.starts_with(">|") => Way::Right,
        // The dots of a path are all that finds a function.
        _ if operator.contains('.') || operator.starts_with(char::is_alphabetic) => Way::Plain,
        "=" | "<>" | "<" | ">" | "<=" | ">=" | "==" | "!=" | "@" | "^" | "::" | "+" | "-" | "*" | "/" | "%" | "**" | "&&" | "||" | "&"
        | "," | ":=" | "<-" => Way::Plain,
        _ => Way::Called,
    }
}

fn is_test(operator: &str) -> bool {
    matches!(operator, "||" | "or" | "&&" | "&")
}

fn is_comparison(operator: &str) -> bool {
    !is_test(operator) && (operator.starts_with(['=', '<', '>', '|', '&', '$']) || operator == "!=")
}

fn is_concatenation(operator: &str) -> bool {
    operator.starts_with(['@', '^'])
}
