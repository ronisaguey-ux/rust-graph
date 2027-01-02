//! What is Dart's own in the tree both its readers build: `src/parser/dart.rs`
//! from tokens and `src/deep_facts/dart.rs` from the CST. The nodes are those of
//! D. What the tree records is in `dart_record.rs`.
//!
//! - A name that starts with a dot is a member of the type that is expected
//!   where it stands: `.a`.
//! - A `Declared` as the left of a `Pair` is a label.
//! - An `Instance` is a cascade: a value, and what is done to it before it is
//!   handed on.
//! - `A()` as a name is an object that has been made already.

use super::d_tree::{name, Expr, Module, Node, Routine, Type};

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// True for the name of a type, which has a capital letter: `A`, `_A`, `a.A`.
pub(crate) fn is_class(path: &str) -> bool {
    path.rsplit('.').next().is_some_and(|last| last.trim_start_matches('_').starts_with(char::is_uppercase))
}

/// `$a` in a string.
pub(crate) fn reference(word: &[u8], line: u32) -> Expr {
    Expr::new(name(&word[1..]), line, line)
}

/// The path of a type: `a.B` for `a.B<C>?`. A record, a function and a basic
/// type have none.
fn path_of(of: &[u8]) -> Option<String> {
    let of = String::from_utf8_lossy(of);
    let (path, rest) = of.split_at(of.find(['<', '?', '(', ' ', '\n']).unwrap_or(of.len()));
    let function = rest.rsplit_once('(').is_some_and(|(before, _)| before.contains("Function"));
    (is_class(path) && path != "Function" && !function).then(|| path.to_string())
}

pub(crate) fn kind(of: &[u8], line: u32) -> Expr {
    path_of(of).map_or_else(|| Expr::nothing(line, line), |path| Expr::new(Node::Name(path), line, line))
}

/// `typedef A = b.C;` and `typedef A<T> = Map<String, T>;`: declares `A`
/// as a type whose base is `b.C` (or `Map`). Function and record typedefs
/// have no class base and are ignored.
pub(crate) fn alias(source: &[u8], line: u32) -> Option<Node> {
    let source = String::from_utf8_lossy(source);
    let rest = source.strip_prefix("typedef")?;
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut depth = 0usize;
    let eq = rest
        .char_indices()
        .find(|(_, ch)| match ch {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth = depth.saturating_sub(1);
                false
            }
            '=' => depth == 0,
            _ => false,
        })?
        .0;
    let lhs = rest[..eq].trim();
    let name = lhs.split(|ch: char| ch == '<' || ch.is_whitespace()).next()?.trim();
    if name.is_empty() || !name.chars().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '$')) {
        return None;
    }
    let rhs = rest[eq + 1..].trim().trim_end_matches(';').trim();
    if rhs.starts_with('(') {
        return None;
    }
    let target = path_of(rhs.as_bytes())?;
    Some(Node::Type(Box::new(Type {
        name: Some(name.to_string()),
        bases: vec![Expr::new(Node::Name(target), line, line)],
        body: Vec::new(),
    })))
}

/// `a`, `this.a` and `super.a` among parameters.
pub(crate) fn declared(word: &[u8], line: u32) -> Expr {
    Expr::declared(last(word), line)
}

pub(crate) fn typed(of: &[u8], word: &[u8], line: u32, at: u32) -> Expr {
    Expr::typed(kind(of, line), last(word), at)
}

fn last(word: &[u8]) -> &[u8] {
    word.rsplit(|byte| *byte == b'.').next().unwrap_or(word).trim_ascii()
}

/// `a.b`. `A.new` is what makes an `A`.
pub(crate) fn member(base: Expr, name: &[u8], at: u32) -> Expr {
    match &base.node {
        Node::Name(of) if name == b"new" && is_class(of) => base,
        _ => Expr::member(settled(base), name, at),
    }
}

/// What is read off a cascade is no part of its path.
fn settled(base: Expr) -> Expr {
    match base.node {
        Node::Instance(..) => {
            let (line, end) = (base.line, base.end);
            Expr::new(Node::Merge(vec![base]), line, end)
        }
        _ => base,
    }
}

pub(crate) fn call(callee: Expr, args: Vec<Expr>, end: u32) -> Expr {
    Expr::call(settled(callee), args, end)
}

/// `target = value`, and the `:` that older code writes for it.
pub(crate) fn assign(op: &[u8], target: Expr, value: Expr) -> Expr {
    let op = if op == b":" { b"=" } else { op };
    Expr::assign(op, stored(target), value)
}

/// What a pattern stores into: the values in it, without their labels.
fn stored(target: Expr) -> Expr {
    let (line, end) = (target.line, target.end);
    match target.node {
        Node::Merge(items) => Expr::new(Node::Merge(items.into_iter().map(stored).collect()), line, end),
        Node::Pair(_, value) => stored(*value),
        node => Expr { node, ..target },
    }
}

/// One step of a cascade, or of the path behind it.
pub(crate) enum Step {
    Member(Vec<u8>, u32),
    Call(Vec<Expr>, u32),
    Index(Vec<Expr>, u32),
}

/// The class of what `A(b)` makes.
pub(crate) fn made(value: &Expr) -> Option<String> {
    match &value.node {
        Node::Call(callee, _) => callee.path().filter(|path| is_class(path)),
        Node::Instance(base, _) => made(base),
        _ => None,
    }
}

/// `base..steps = value`
pub(crate) fn cascade(base: Expr, steps: Vec<Step>, value: Option<(&[u8], Expr)>, end: u32) -> Expr {
    let line = base.line;
    let (base, mut done) = match base.node {
        Node::Instance(inner, done) => (*inner, done),
        _ => (base, Vec::new()),
    };
    let object = base.path().or_else(|| made(&base).map(|class| format!("{class}()")));
    let at = steps.iter().find_map(|step| if let Step::Member(_, at) = step { Some(*at) } else { None }).unwrap_or(end);
    let object = Expr::new(object.map_or(Node::Constant, Node::Name), at, at);
    let target = steps.into_iter().fold(object, |left, step| match step {
        Step::Member(name, at) => member(left, &name, at),
        Step::Call(args, end) => call(left, args, end),
        Step::Index(items, end) => Expr::new(Node::Index(Box::new(left), items), at, end),
    });
    done.push(match value {
        Some((op, value)) => assign(op, target, value),
        None => target,
    });
    Expr::new(Node::Instance(Box::new(base), done), line, end)
}

/// What a function does.
pub(crate) enum Code {
    Block(Vec<Expr>),
    /// `=> a`
    Value(Expr),
    /// `= A.b`: another constructor makes the object.
    Other(Expr),
}

/// The name a function has: `b` for `A.b`, `operator==` for `operator ==`.
fn routine_name(word: &[u8]) -> String {
    let compact: std::borrow::Cow<'_, [u8]> = if word.iter().any(u8::is_ascii_whitespace) {
        std::borrow::Cow::Owned(word.iter().copied().filter(|byte| !byte.is_ascii_whitespace()).collect())
    } else {
        std::borrow::Cow::Borrowed(word)
    };
    let word = compact.as_ref();
    if word.strip_prefix(b"operator").is_some_and(|sign| sign.first().is_some_and(u8::is_ascii_punctuation)) {
        return text(word);
    }
    text(word.strip_suffix(b".new").unwrap_or(word).rsplit(|byte| *byte == b'.').next().unwrap_or(word))
}

/// `of name(params) : before { ... }`
pub(crate) fn routine(of: &[u8], word: &[u8], params: Vec<Expr>, before: Vec<Expr>, code: Option<Code>, line: u32, end: u32) -> Expr {
    let mut body = before;
    let mut silent = of == b"void";
    match code {
        Some(Code::Block(items)) => (body, silent) = (body.into_iter().chain(items).collect(), true),
        Some(Code::Value(value)) => body.push(value),
        Some(Code::Other(of)) => {
            let end = of.end;
            body.push(call(of, Vec::new(), end));
        }
        None => silent = true,
    }
    let fn_name = routine_name(word);
    let ret = path_of(of);
    let func = Expr::new(Node::Routine(Box::new(Routine { name: Some(fn_name.clone()), params, body, silent })), line, end);
    if let Some(ret) = ret {
        if !fn_name.is_empty() && fn_name != "this" {
            let decl = Expr::new(
                Node::Declared(Some(Box::new(Expr::new(Node::Name(ret), line, line))), format!("returns {fn_name}")),
                line,
                line,
            );
            return Expr::new(Node::Body(vec![decl, func]), line, end);
        }
    }
    func
}

/// `(params) { ... }`, `(params) => a`
pub(crate) fn closure(params: Vec<Expr>, code: Option<Code>, line: u32, end: u32) -> Expr {
    let (body, silent) = match code {
        Some(Code::Block(items)) => (items, true),
        Some(Code::Value(value) | Code::Other(value)) => (vec![value], false),
        None => (Vec::new(), true),
    };
    Expr::new(Node::Routine(Box::new(Routine { params, body, silent, name: None })), line, end)
}

/// `${ ... }`
pub(crate) fn interpolated(mut items: Vec<Expr>, line: u32, end: u32) -> Expr {
    match items.len() {
        1 => items.remove(0),
        _ => Expr::new(Node::Merge(items), line, end),
    }
}

/// `a.named(b)` in an `enum`: a value of it, which one of its constructors makes.
pub(crate) fn item(word: &[u8], named: Option<&[u8]>, args: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let of = Expr::new(name(b"this"), line, line);
    let of = match named {
        Some(named) => Expr::member(of, named, line),
        None => of,
    };
    let body = args.map(|args| Expr::call(of, args, end)).into_iter().collect();
    Expr::new(Node::Routine(Box::new(Routine { name: Some(text(word)), params: Vec::new(), body, silent: true })), line, end)
}

/// `class name(params) extends bases { body }`. The parameters are those of its
/// constructor. What an extension without a name declares belongs to its base.
pub(crate) fn header(word: Option<&[u8]>, params: Option<Vec<Expr>>, bases: Vec<Expr>, mut body: Vec<Expr>, line: u32) -> Node {
    let name = word.map(text).or_else(|| bases.first().and_then(Expr::path).map(|path| path.rsplit('.').next().unwrap_or_default().to_string()));
    if let (Some(params), Some(name)) = (params, &name) {
        body.insert(0, routine(b"", name.as_bytes(), params, Vec::new(), None, line, line));
    }
    let bases = if word.is_some() { bases } else { Vec::new() };
    Node::Type(Box::new(Type { name, bases, body }))
}

/// `@a.B(c)`, which makes one, and `@a.b`. `@override` names nothing that runs.
pub(crate) fn annotation(word: &[u8], args: Option<Vec<Expr>>, line: u32, end: u32) -> Expr {
    let path = text(word);
    let path = path[1..].split('<').next().unwrap_or_default();
    let mut parts = path.split('.').map(str::trim);
    let first = Expr::new(Node::Name(parts.next().unwrap_or_default().to_string()), line, line);
    let of = parts.fold(first, |base, part| member(base, part.as_bytes(), line));
    match args {
        Some(args) => call(of, args, end),
        None if matches!(of.node, Node::Member(..)) => of,
        None => Expr::nothing(line, end),
    }
}

/// `import 'a.dart' if (b) 'c.dart' as d`. What a file exports, and what its
/// parts declare, can be used by who imports it. `show e` names all that is
/// taken from the file, and `hide f` leaves `f` out.
pub(crate) fn directive(source: &[u8]) -> Node {
    let source = String::from_utf8_lossy(source);
    let word = source.split(|byte: char| !byte.is_alphabetic()).next().unwrap_or_default();
    let (mut paths, mut alias, mut depth, mut rest) = (Vec::new(), String::new(), 0, &source[word.len()..]);
    let (mut names, mut hidden, mut list) = (Vec::new(), Vec::new(), "");
    while let Some(first) = rest.chars().next() {
        let quote = &rest[..first.len_utf8()];
        let mut length = quote.len();
        match first {
            '\'' | '"' => {
                let inner = &rest[1..];
                let end = inner.find(first).unwrap_or(inner.len());
                if depth == 0 && end > 0 {
                    paths.push(inner[..end].to_string());
                }
                length = (end + 2).min(rest.len());
            }
            '(' => depth += 1,
            ')' => depth -= 1,
            '/' if rest.starts_with("//") => length = rest.find('\n').unwrap_or(rest.len()),
            '/' if rest.starts_with("/*") => length = rest.find("*/").map_or(rest.len(), |end| end + 2),
            _ if first.is_alphanumeric() || matches!(first, '_' | '$') => {
                length = rest.find(|byte: char| !byte.is_alphanumeric() && !matches!(byte, '_' | '$')).unwrap_or(rest.len());
                match (&rest[..length], list) {
                    (of @ ("as" | "show" | "hide"), _) => list = of,
                    (name, "as") => (alias, list) = (name.to_string(), ""),
                    (name, "show") => names.push(name.to_string()),
                    (name, "hide") => hidden.push(name.to_string()),
                    _ => {}
                }
            }
            _ => {}
        }
        rest = &rest[length..];
    }
    let shown = word != "import";
    let paths = if word == "library" { Vec::new() } else { paths };
    if !names.is_empty() && alias.is_empty() {
        let mut out = Vec::with_capacity(paths.len() * names.len());
        for path in &paths {
            for name in &names {
                if !hidden.iter().any(|h| h == name) {
                    out.push(Module { path: path.clone(), alias: name.clone(), name: name.clone(), open: false, shown });
                }
            }
        }
        return Node::Import(out);
    }
    let mut out = Vec::with_capacity(paths.len() * (1 + hidden.len()));
    for path in paths {
        for name in &hidden {
            out.push(Module { path: path.clone(), alias: alias.clone(), name: name.clone(), open: true, shown });
        }
        out.push(Module { path, alias: alias.clone(), open: alias.is_empty(), shown, ..Module::default() });
    }
    Node::Import(out)
}

/// `target = value` where a pattern stores a part of what is matched.
fn bound(target: Expr, value: Expr) -> Expr {
    let (line, end) = (target.line, target.end);
    Expr::new(Node::Assign(Box::new(target), Box::new(value), false), line, end)
}

/// What is matched against: `A.b` is read, and `A(c: var d)` declares `d`. A
/// name that is only compared with is not stored in.
fn pattern(expr: Expr) -> Expr {
    let (line, end) = (expr.line, expr.end);
    let node = match expr.node {
        Node::Name(_) | Node::Member(..) => {
            let path = expr.path().unwrap_or_default();
            let named = path.rsplit_once('.').is_some_and(|(of, last)| (of.is_empty() || is_class(of)) && !last.is_empty());
            return if named { Expr::call(expr, Vec::new(), end) } else { Expr::nothing(line, end) };
        }
        Node::Merge(items) => Node::Merge(items.into_iter().map(pattern).collect()),
        Node::Pair(_, value) => return pattern(*value),
        node => node,
    };
    Expr::new(node, line, end)
}

/// `left case right`, `left when right`. A condition is a `Body`.
pub(crate) fn matched(op: &[u8], left: Expr, right: Expr) -> Expr {
    let (line, end) = (left.line, right.end);
    if op == b"case" {
        return Expr::new(Node::Assign(Box::new(pattern(right)), Box::new(left), false), line, end);
    }
    let test = Expr::body(vec![right], end, end);
    Expr::body(vec![left, test], line, end)
}

/// `case value:`, `case value when test:`, `default:`
pub(crate) fn label(value: Option<Expr>, line: u32, end: u32) -> Expr {
    let values = match value {
        Some(Expr { node: Node::Body(mut parts), .. }) if parts.len() == 2 => {
            let test = parts.pop();
            parts.into_iter().map(pattern).chain(test).collect()
        }
        value => value.map(pattern).into_iter().collect(),
    };
    Expr::new(Node::Case(values), line, end)
}

/// `switch (of) { case a: ... default: ... }`. The labels are among the
/// statements; those that follow each other share an arm.
pub(crate) fn switched(of: Expr, items: Vec<Expr>, line: u32, end: u32) -> Expr {
    type Arm = (Vec<Expr>, bool, Vec<Expr>, u32);
    let subject = of.path();
    let mut before = vec![Expr::new(Node::Merge(vec![of]), line, line)];
    let mut arms: Vec<Arm> = Vec::new();
    for item in items {
        let at = item.line;
        let Node::Case(values) = item.node else {
            arms.last_mut().map_or(&mut before, |(_, _, held, _)| held).push(item);
            continue;
        };
        let default = values.is_empty();
        let tests = values.into_iter().map(|value| {
            let mut names = Vec::new();
            value.names(&mut names);
            if names.is_empty() || matches!(value.node, Node::Body(_)) {
                return value;
            }
            bound(value, Expr::new(subject.clone().map_or(Node::Constant, Node::Name), at, at))
        });
        match arms.last_mut() {
            Some((before, any, held, _)) if held.is_empty() => {
                before.extend(tests);
                *any |= default;
            }
            _ => arms.push((tests.collect(), default, Vec::new(), at)),
        }
    }
    let arms = arms.into_iter().map(|(tests, any, held, at)| {
        let last = held.last().map_or(at, |last| last.end);
        ((!any || !tests.is_empty()).then(|| Expr::body(tests, at, at)), Expr::body(held, at, last))
    });
    before.push(Expr::new(Node::Branch(arms.collect()), line, end));
    Expr::body(before, line, end)
}

/// `for (targets in list) body` and `for (a; b; c) body`, with the parts of the
/// head.
pub(crate) fn looped(walks: bool, mut head: Vec<Vec<Expr>>, body: Expr, line: u32) -> Node {
    if !walks {
        return Expr::counted(head, body, line);
    }
    let targets: Vec<Expr> = head.remove(0).into_iter().map(stored).collect();
    let count = targets.len();
    Expr::walked(targets.into_iter().chain(head.into_iter().flatten()).collect(), count, body, line)
}

/// `for (a in b) c` in a list, which holds each `c`.
pub(crate) fn collected(walks: bool, mut head: Vec<Vec<Expr>>, value: Expr, line: u32) -> Node {
    let end = value.end;
    let (mut before, test, step) = if walks {
        let Node::Body(mut items) = looped(true, head, Expr::nothing(line, line), line) else { return Node::Constant };
        items.truncate(1);
        (items, Vec::new(), Vec::new())
    } else {
        head.resize_with(3, Vec::new);
        let step = head.pop().unwrap_or_default();
        let test = head.pop().unwrap_or_default();
        (head.pop().unwrap_or_default(), test, step)
    };
    let held = Expr::body(step.into_iter().chain([value]).collect(), line, end);
    let test = Expr::new(Node::Merge(test), line, line);
    before.push(Expr::new(Node::Branch(vec![(Some(test), held)]), line, end));
    Node::Body(before)
}

/// `on of catch (names) { ... }`
pub(crate) fn handler(of: Option<&[u8]>, names: Vec<Expr>, body: Expr) -> (Option<String>, Expr) {
    let (line, end) = (body.line, body.end);
    let mut found = Vec::new();
    names.iter().for_each(|name| name.names(&mut found));
    let mut names = found.into_iter();
    let first = names.next();
    let class = of.and_then(|of| path_of(of.strip_prefix(b"on").unwrap_or(of).trim_ascii_start()));
    let typed = first.clone().zip(class).map(|(name, class)| {
        Expr::typed(Expr::new(Node::Name(class), line, line), name.as_bytes(), line)
    });
    let trace = names.next().map(|name| bound(Expr::declared(name.as_bytes(), line), Expr::nothing(line, line)));
    (first, Expr::body(typed.into_iter().chain(trace).chain([body]).collect(), line, end))
}

/// `throw a`: no function results in it.
pub(crate) fn thrown(value: Option<Expr>, line: u32, end: u32) -> Expr {
    Expr::body(vec![Expr::new(Node::Merge(value.into_iter().collect()), line, end), Expr::nothing(end, end)], line, end)
}
