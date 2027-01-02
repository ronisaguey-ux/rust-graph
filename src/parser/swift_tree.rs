//! What is Swift's own in the tree both its readers build: `src/parser/swift.rs`
//! from tokens and `src/deep_facts/swift.rs` from the CST. The nodes are those of
//! D. What the tree records is in `swift_record.rs`.
//!
//! A name that starts with a dot is a member of the type that is expected where
//! it stands: `.a`. A `Declared` as the left of a `Pair` is a label.

use super::d_tree::{Expr, Module, Node, Routine, Type};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// The name without its backticks, and without the mark of `init?` and `#a`.
pub(crate) fn bare(name: &[u8]) -> &[u8] {
    match name {
        [b'`', inner @ .., b'`'] => inner,
        [inner @ .., b'?' | b'!'] if inner == b"init" => inner,
        [b'#', inner @ ..] => inner,
        _ => name,
    }
}

/// `$a` is made from `a`, and `$0` is what a closure gets.
pub(crate) fn name(word: &[u8]) -> Node {
    match word {
        [b'$', first, ..] if !first.is_ascii_digit() => Node::Name(text(&word[1..])),
        _ => Node::Name(text(bare(word))),
    }
}

/// True when `s` has a `->` outside `<...>` and `[...]` (a function type, not
/// a generic argument such as `Protected<(() -> Void)?>`).
fn has_top_level_arrow(s: &str) -> bool {
    let bytes = s.as_bytes();
    let (mut angle, mut bracket) = (0u32, 0u32);
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => angle += 1,
            b'>' => angle = angle.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b'-' if angle == 0 && bracket == 0 && bytes.get(i + 1) == Some(&b'>') => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// If `s` starts with `(` and encloses a single type (no top-level `,`),
/// returns the trimmed slice inside the matching `)`.
fn unwrap_single_paren(s: &str) -> Option<&str> {
    let rest = s.strip_prefix('(')?;
    let (mut paren, mut angle, mut bracket) = (1u32, 0u32, 0u32);
    for (idx, b) in rest.bytes().enumerate() {
        match b {
            b'(' => paren += 1,
            b')' => {
                paren -= 1;
                if paren == 0 {
                    let inner = rest[..idx].trim();
                    return (!inner.is_empty()).then_some(inner);
                }
            }
            b'<' => angle += 1,
            b'>' => angle = angle.saturating_sub(1),
            b'[' => bracket += 1,
            b']' => bracket = bracket.saturating_sub(1),
            b',' if paren == 1 && angle == 0 && bracket == 0 => return None,
            _ => {}
        }
    }
    None
}

/// The path of the type that `: any A.B<C>?` or `: (any A.B<C>)?` names. A
/// list, a tuple and a function name none.
fn path_of(of: &[u8]) -> Option<String> {
    let owned;
    let raw = match std::str::from_utf8(of) {
        Ok(s) => s,
        Err(_) => {
            owned = String::from_utf8_lossy(of).into_owned();
            &owned
        }
    };
    let mut of = raw.trim_start_matches([':', '-', '>']).trim_start();
    if has_top_level_arrow(of) {
        return None;
    }
    loop {
        while let Some((word, rest)) = of.split_once(char::is_whitespace) {
            let word = word.trim_end_matches(')');
            let qualifies = matches!(word, "any" | "some" | "inout" | "borrowing" | "consuming" | "sending" | "each" | "isolated");
            if !qualifies && !word.starts_with('@') && !word.starts_with("nonisolated") {
                break;
            }
            of = rest.trim_start();
        }
        let Some(inner) = unwrap_single_paren(of) else { break };
        of = inner;
    }
    let path = of.split(|byte: char| !byte.is_alphanumeric() && !matches!(byte, '_' | '.')).next().unwrap_or_default();
    let named = path.starts_with(|first: char| first.is_uppercase() || first == '_');
    named.then(|| path.trim_end_matches('.').to_string())
}

pub(crate) fn kind(of: &[u8], line: u32) -> Expr {
    path_of(of).map_or_else(|| Expr::nothing(line, line), |path| Expr::new(Node::Name(path), line, line))
}

/// `inner: T`
pub(crate) fn typed(inner: Expr, of: &[u8], end: u32) -> Expr {
    let line = inner.line;
    match inner.node {
        Node::Declared(None, name) => Expr::new(Node::Declared(Some(Box::new(kind(of, line))), name), line, end),
        node => Expr::new(node, line, end),
    }
}

/// `base.name`. `A.self` is `A`, `A.init` makes one, and `a.0` is a part of `a`.
pub(crate) fn member(base: Expr, name: &[u8], at: u32) -> Expr {
    let class = matches!(&base.node, Node::Name(of) if of.starts_with(char::is_uppercase));
    match bare(name) {
        b"self" => base,
        b"init" if class => base,
        [first, ..] if first.is_ascii_digit() => base,
        name => Expr::member(base, name, at),
    }
}

/// `label: value`
pub(crate) fn argument(label: &[u8], value: Option<Expr>, line: u32) -> Expr {
    let value = value.unwrap_or_else(|| Expr::nothing(line, line));
    let label = label.strip_suffix(b":").unwrap_or(label).trim_ascii_end();
    Expr::pair(Expr::declared(bare(label), line), value)
}

/// `callee { ... }`: one more argument of the call before it.
pub(crate) fn trailed(callee: Expr, closure: Expr) -> Expr {
    let (line, end) = (callee.line, closure.end);
    match callee.node {
        Node::Call(inner, mut args) => {
            args.push(closure);
            Expr::new(Node::Call(inner, args), line, end)
        }
        _ => Expr::call(callee, vec![closure], end),
    }
}

/// `{ [a = b] c in d }`. A closure keeps what it captures under a new name.
pub(crate) fn closure(captures: Vec<Expr>, params: Vec<Expr>, body: Vec<Expr>, line: u32, end: u32) -> Expr {
    let kept = captures.into_iter().filter(|item| matches!(item.node, Node::Assign(..)));
    let body = kept.chain(body).collect();
    Expr::new(Node::Routine(Box::new(Routine { params, body, ..Routine::default() })), line, end)
}

/// `#selector(getter: A.b(_:))` names `A.b`, which is called later.
pub(crate) fn selector(source: &[u8], line: u32) -> Expr {
    let inner = source.split(|byte| *byte == b'(').nth(1).unwrap_or_default();
    let inner = inner.split(|byte| *byte == b':').next_back().unwrap_or_default().trim_ascii();
    let mut parts = inner.split(|byte| *byte == b'.').map(<[u8]>::trim_ascii).filter(|part| !part.is_empty());
    let Some(first) = parts.next() else { return Expr::nothing(line, line) };
    let first = Expr::new(name(first), line, line);
    let path = parts.map(|part| part.strip_suffix(b")").unwrap_or(part)).fold(first, |base, part| member(base, part, line));
    Expr::call(path, Vec::new(), line)
}

/// `import a.B`, `import struct a.B`
pub(crate) fn import(source: &[u8]) -> Node {
    let source = text(source);
    let words: Vec<&str> = source.split_whitespace().skip(1).collect();
    let kinds = ["struct", "class", "enum", "protocol", "typealias", "func", "let", "var"];
    let path = match &words[..] {
        [kind, rest @ ..] if kinds.contains(kind) && !rest.is_empty() => rest.concat(),
        words => words.concat(),
    };
    let alias = path.rsplit('.').next().unwrap_or_default().to_string();
    Node::Import(vec![Module { path, alias, ..Module::default() }])
}

/// What a `switch` or an `if case` tests for: `.a(let b)` names a case of an
/// `enum` and declares `b`. A name that is only compared with is not stored in.
pub(crate) fn pattern(expr: Expr) -> Expr {
    let (line, end) = (expr.line, expr.end);
    let node = match expr.node {
        Node::Call(callee, args) => {
            let named = pattern(*callee);
            Node::Merge(std::iter::once(named).chain(args.into_iter().map(pattern)).collect())
        }
        Node::Name(_) | Node::Member(..) => {
            let path = expr.path().unwrap_or_default();
            let (of, last) = path.rsplit_once('.').unwrap_or(("A", ""));
            let named = !last.is_empty() && of.rsplit('.').next().is_some_and(|of| of.is_empty() || of.starts_with(char::is_uppercase));
            return if named { Expr::call(expr, Vec::new(), end) } else { Expr::nothing(line, end) };
        }
        Node::Merge(items) => Node::Merge(items.into_iter().map(pattern).collect()),
        Node::Pair(_, value) => return pattern(*value),
        Node::Assign(target, value, reads) => Node::Assign(Box::new(pattern(*target)), value, reads),
        node => node,
    };
    Expr::new(node, line, end)
}

/// `target = value`. What `.init(a)` makes is what the target is declared as.
pub(crate) fn assign(op: &[u8], target: Expr, mut value: Expr) -> Expr {
    if let (Node::Declared(Some(of), _), Node::Call(callee, _)) = (&target.node, &mut value.node) {
        if let (Node::Name(made), Some(path)) = (&mut callee.node, of.path()) {
            if made == ".init" {
                *made = path;
            }
        }
    }
    Expr::assign(op, target, value)
}

/// `pattern = value` where the pattern has been read already.
fn bound(pattern: Expr, value: Expr) -> Expr {
    let (line, end) = (pattern.line, pattern.end);
    Expr::new(Node::Assign(Box::new(pattern), Box::new(value), false), line, end)
}

/// `get { ... }`, `set(a) { ... }`: only what a getter ends in is the value.
pub(crate) fn accessor(word: &[u8], params: Vec<Expr>, body: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let Some(body) = body else { return Expr::nothing(line, end) };
    let alone = matches!(word, b"get" | b"_read" | b"read") && body.len() == 1;
    let given = params.into_iter().map(|param| bound(param, Expr::nothing(line, line)));
    let last = (!alone).then(|| Expr::nothing(end, end));
    Expr::body(given.chain(body).chain(last).collect(), line, end)
}

/// What a function or a variable does: a block, or the accessors that have one.
pub(crate) enum Code {
    Block(Vec<Expr>),
    Accessors(Vec<Expr>),
}

impl Code {
    /// The statements, and whether the last one is the result.
    fn read(self, line: u32, end: u32) -> Option<(Vec<Expr>, bool)> {
        match self {
            Code::Block(items) => {
                let alone = items.len() == 1;
                Some((items, alone))
            }
            Code::Accessors(mut items) => {
                items.retain(|item| matches!(item.node, Node::Body(_)));
                match items.len() {
                    0 => None,
                    1 => Some((items, true)),
                    _ => {
                        let arms = items.into_iter().map(|item| (None, item)).collect();
                        Some((vec![Expr::new(Node::Branch(arms), line, end)], true))
                    }
                }
            }
        }
    }
}

/// `func name(params) -> result { ... }`
pub(crate) fn routine(name: &[u8], params: Vec<Expr>, result: Option<&[u8]>, code: Option<Code>, line: u32, end: u32) -> Node {
    let (body, alone) = code.and_then(|code| code.read(line, end)).unwrap_or_default();
    let nothing = result.is_none_or(|result| matches!(result.trim_ascii_end(), [.., b'V', b'o', b'i', b'd'] | [.., b'(', b')']));
    let silent = !alone || nothing && name != b"subscript";
    let fn_name = text(bare(name));
    let ret = result.and_then(path_of).filter(|ret| !matches!(ret.as_str(), "Void" | "Never"));
    let func = Node::Routine(Box::new(Routine { name: Some(fn_name.clone()), params, body, silent }));
    if let Some(ret) = ret {
        if !fn_name.is_empty() {
            let decl = Expr::new(Node::Declared(Some(Box::new(Expr::new(Node::Name(ret), line, line))), format!("returns {fn_name}")), line, line);
            return Node::Body(vec![decl, Expr::new(func, line, end)]);
        }
    }
    func
}

/// `name = value { ... }` after `let` or `var`: what it holds, and the function
/// that is run where it is read or stored.
pub(crate) fn property(binding: Expr, code: Option<Code>, end: u32) -> Vec<Expr> {
    let line = binding.line;
    let mut names = Vec::new();
    binding.names(&mut names);
    let read = code.and_then(|code| code.read(line, end)).zip(names.pop());
    let routine = read.map(|((body, alone), name)| {
        let routine = Routine { name: Some(name), params: Vec::new(), body, silent: !alone };
        Expr::new(Node::Routine(Box::new(routine)), line, end)
    });
    std::iter::once(binding).chain(routine).collect()
}

/// `case a(b: B)` of an `enum`: what makes one is called as a function is.
pub(crate) fn item(name: &[u8], params: Vec<Expr>) -> Node {
    Node::Routine(Box::new(Routine { name: Some(text(bare(name))), params, body: Vec::new(), silent: true }))
}

pub(crate) fn header(name: Option<&[u8]>, bases: Vec<Expr>, body: Vec<Expr>) -> Node {
    // `extension A.B<C>` adds to `B`.
    let name = name.and_then(path_of).or_else(|| name.map(|name| text(bare(name))));
    let name = name.map(|name| name.rsplit('.').next().unwrap_or_default().to_string());
    Node::Type(Box::new(Type { name, bases, body }))
}

/// `guard tests else { ... }`
pub(crate) fn guarded(test: Expr, other: Option<Expr>, line: u32) -> Node {
    let arms = std::iter::once((Some(test), Expr::nothing(line, line))).chain(other.map(|other| (None, other)));
    Node::Branch(arms.collect())
}

/// `for targets in list where test { ... }`. The targets are a `Body`.
pub(crate) fn walked(targets: Expr, list: Option<Expr>, test: Option<Expr>, body: Expr, line: u32) -> Node {
    let list = list.unwrap_or_else(|| Expr::nothing(line, line));
    let test = test.unwrap_or_else(|| Expr::nothing(line, line));
    let end = body.end;
    let targets = match targets.node {
        Node::Body(items) => Expr::new(Node::Merge(items), line, line),
        _ => targets,
    };
    Node::Body(vec![bound(targets, list), Expr::new(Node::While(Box::new(test), Box::new(body)), line, end)])
}

/// `switch of { case a where b: ... default: ... }`. The labels are among the
/// statements, and a condition of theirs is a `Body`.
pub(crate) fn switched(of: Expr, items: Vec<Expr>, line: u32, end: u32) -> Node {
    let subject = of.path();
    let mut before = vec![Expr::new(Node::Merge(vec![of]), line, line)];
    let mut arms: Vec<(Option<Expr>, Vec<Expr>, u32)> = Vec::new();
    for item in items {
        let at = item.line;
        let Node::Case(values) = item.node else {
            arms.last_mut().map_or(&mut before, |(_, held, _)| held).push(item);
            continue;
        };
        let tests = values.into_iter().map(|value| {
            let mut names = Vec::new();
            value.names(&mut names);
            if names.is_empty() || matches!(value.node, Node::Body(_)) {
                return value;
            }
            let of = subject.clone().map_or(Node::Constant, Node::Name);
            bound(value, Expr::new(of, at, at))
        });
        let tests: Vec<Expr> = tests.collect();
        arms.push(((!tests.is_empty()).then(|| Expr::body(tests, at, at)), Vec::new(), at));
    }
    let arms = arms.into_iter().map(|(test, held, at)| {
        let last = held.last().map_or(at, |last| last.end);
        (test, Expr::body(held, at, last))
    });
    before.push(Expr::new(Node::Branch(arms.collect()), line, end));
    Node::Body(before)
}

/// `catch a where b { ... }`: without a pattern the error is `error`.
pub(crate) fn handler(tests: Vec<Expr>, body: Expr) -> (Option<String>, Expr) {
    if tests.is_empty() {
        return (Some("error".to_string()), body);
    }
    let (line, end) = (tests[0].line, body.end);
    let mut items: Vec<Expr> = tests
        .into_iter()
        .map(|test| match test.node {
            Node::Body(_) => test,
            _ => bound(test, Expr::nothing(line, line)),
        })
        .collect();
    items.push(body);
    (None, Expr::body(items, line, end))
}

/// `throw a`: no function results in it.
pub(crate) fn thrown(value: Option<Expr>, line: u32, end: u32) -> Node {
    Node::Body(vec![Expr::new(Node::Merge(value.into_iter().collect()), line, end), Expr::nothing(end, end)])
}

pub(crate) const SWIFT_HIDDEN: u8 = 1;
pub(crate) const SWIFT_CASE: u8 = 2;
pub(crate) const SWIFT_ENUM: u8 = 4;
pub(crate) const SWIFT_OPEN_MEMBERS: u8 = 8;

/// True for the words that let another module use what is declared.
pub(crate) fn exposes(modifier: &[u8]) -> bool {
    matches!(modifier, b"public" | b"open")
}

/// True for an explicit access modifier that keeps a member non-public inside a
/// `public extension`. `private(set)` restricts only the setter, not the getter.
pub(crate) fn hides(modifier: &[u8]) -> bool {
    matches!(modifier, b"private" | b"fileprivate" | b"internal" | b"package")
}

/// Marks what a statement declares as explicitly non-public.
pub(crate) fn concealed(expr: &mut Expr) {
    if let Node::Body(items) = &mut expr.node {
        items.iter_mut().for_each(concealed);
    }
    expr.swift_flags |= SWIFT_HIDDEN;
}

/// Marks a direct member of a `public protocol` or `public extension` as public
/// unless it carries an explicit narrower access modifier.
fn expose_member(expr: &mut Expr) {
    if expr.swift_flags & SWIFT_HIDDEN != 0 {
        return;
    }
    match &mut expr.node {
        Node::Body(items) => items.iter_mut().for_each(expose_member),
        Node::Routine(_) => expr.shown = true,
        Node::Type(_) => exposed(expr),
        _ => {}
    }
}

/// Marks what a statement declares as public, propagating Swift's inherited
/// visibility to `public enum` cases and direct `public protocol` /
/// `public extension` members.
pub(crate) fn exposed(expr: &mut Expr) {
    let flags = expr.swift_flags;
    match &mut expr.node {
        Node::Body(items) => items.iter_mut().for_each(exposed),
        Node::Type(of) if flags & SWIFT_ENUM != 0 => {
            for item in &mut of.body {
                if item.swift_flags & SWIFT_CASE != 0 {
                    item.shown = true;
                }
            }
        }
        Node::Type(of) if flags & SWIFT_OPEN_MEMBERS != 0 => {
            of.body.iter_mut().for_each(expose_member);
        }
        _ => {}
    }
    expr.shown = true;
}
