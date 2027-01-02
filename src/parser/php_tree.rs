//! What is PHP's own in the tree both its readers build: `src/parser/php.rs`
//! from tokens and `src/deep_facts/php.rs` from the CST. The nodes are those of
//! D. What the tree records is in `php_record.rs`.
//!
//! - `$a` is `a`, `$this`, `self` and `static` are `self`, and `parent` is
//!   `super`, so that a variable `$parent` is something else.
//! - `A\B` is one name: `A.B`.
//! - A function is `shown` unless it is private or protected, and a parameter if
//!   it is a field of the object as well.
//! - A `Routine` without a name is `silent` if it has a block: `fn` has a value.
//! - What an `Import` opens in a type is a trait.

use super::d_tree::{Expr, Module, Node, Routine, Type};

/// The types that are no classes.
const BASIC: [&str; 18] = [
    "array", "bool", "boolean", "callable", "double", "false", "float", "int", "integer", "iterable", "mixed", "never", "null", "object",
    "parent", "string", "true", "void",
];

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Stack-allocated lowercase keyword, avoiding per-token heap allocation.
#[derive(Copy, Clone)]
pub(crate) struct Word {
    buf: [u8; 24],
    len: u8,
}

impl Word {
    pub(crate) const EMPTY: Self = Self { buf: [0; 24], len: 0 };

    #[inline]
    pub(crate) fn as_slice(&self) -> &[u8] {
        &self.buf[..self.len as usize]
    }

    #[inline]
    fn from_static(s: &[u8]) -> Self {
        let mut buf = [0u8; 24];
        let len = s.len().min(buf.len());
        buf[..len].copy_from_slice(&s[..len]);
        Self { buf, len: len as u8 }
    }
}

/// The keyword that `text` stands for, which may be written in any case: `<?=`
/// is an `echo`, `static function` a `function`, `require_once` an `include`.
pub(crate) fn keyword(text: &[u8]) -> Word {
    if text == b"<?=" {
        return Word::from_static(b"echo");
    }
    if text.eq_ignore_ascii_case(b"implements") {
        return Word::from_static(b"extends");
    }
    if text.len() >= 7 && (text[..7].eq_ignore_ascii_case(b"include") || text[..7].eq_ignore_ascii_case(b"require")) {
        return Word::from_static(b"include");
    }
    if text.len() >= 8 && text[..6].eq_ignore_ascii_case(b"static") {
        if text.len() >= 14 && text[text.len() - 8..].eq_ignore_ascii_case(b"function") {
            return Word::from_static(b"function");
        }
        if text[text.len() - 2..].eq_ignore_ascii_case(b"fn") {
            return Word::from_static(b"fn");
        }
    }
    let mut buf = [0u8; 24];
    let mut len = 0;
    for &byte in text {
        if !byte.is_ascii_alphabetic() || len == buf.len() {
            break;
        }
        buf[len] = byte.to_ascii_lowercase();
        len += 1;
    }
    Word { buf, len: len as u8 }
}

/// `A.B` for `\A\B` and `namespace\A\B`.
fn dotted(path: &str) -> String {
    let path = path.trim();
    if !path.contains('\\') {
        return path.to_string();
    }
    let path = path.get(..10).filter(|word| word.eq_ignore_ascii_case("namespace\\")).map_or(path, |_| &path[10..]);
    path.trim_matches('\\').replace('\\', ".")
}

/// `$a`, or the name of a function, a constant or a type.
pub(crate) fn name(word: &[u8], line: u32) -> Expr {
    let name = match word.strip_prefix(b"$") {
        Some(b"this") => "self".to_string(),
        Some(word) => text(word),
        None if word.eq_ignore_ascii_case(b"self") || word.eq_ignore_ascii_case(b"static") => "self".to_string(),
        None if word.eq_ignore_ascii_case(b"parent") => "super".to_string(),
        None => dotted(&text(word)),
    };
    Expr::new(Node::Name(name), line, line)
}

/// A string without code in it.
pub(crate) fn string(word: &[u8]) -> Node {
    let inner = match word {
        [first @ (b'\'' | b'"'), inner @ .., last] if first == last => inner,
        _ => b"",
    };
    Node::Text(text(inner))
}

/// `$a`, `$a[0]` and `$a->b` in a string.
pub(crate) fn reference(word: &[u8], line: u32) -> Expr {
    let split = |byte: &u8| matches!(byte, b'[' | b'-' | b'?');
    let (first, rest) = word.split_at(word.iter().position(split).unwrap_or(word.len()));
    let base = name(first, line);
    match rest.iter().position(|byte| *byte == b'>') {
        Some(at) if !rest.starts_with(b"[") => Expr::member(base, &rest[at + 1..], line),
        _ => base,
    }
}

/// What stands behind a `->` or a `::`.
pub(crate) enum Key<'a> {
    Word(&'a [u8], u32),
    /// `{$a}` and `$$a`: only what runs says which member it is.
    Code(Vec<Expr>),
}

impl Key<'_> {
    /// `$` before the key.
    pub(crate) fn computed(self) -> Self {
        match self {
            Key::Word(word, line) => Key::Code(vec![name(word, line)]),
            code => code,
        }
    }
}

/// `base->key`, `base::key`. `A::class` is the name of `A`.
pub(crate) fn member(base: Expr, op: &[u8], key: Key, end: u32) -> Expr {
    let line = base.line;
    let index = |base: Expr, items| Expr::new(Node::Index(Box::new(base), items), line, end);
    match key {
        Key::Code(items) => index(base, items),
        Key::Word(word, _) if op == b"::" && word.eq_ignore_ascii_case(b"class") => Expr { end, ..base },
        Key::Word(word, at) => match word.strip_prefix(b"$") {
            Some(word) if op == b"::" => Expr::member(base, word, at),
            Some(_) => index(base, vec![name(word, at)]),
            None => Expr::member(base, word, at),
        },
    }
}

/// `op inner`: a cast, `clone` and `&` name what `inner` does.
pub(crate) fn prefixed(op: &[u8], inner: Expr, line: u32, end: u32) -> Expr {
    match op {
        b"$" => Expr::new(Node::Index(Box::new(Expr::nothing(line, line)), vec![inner]), line, end),
        _ => inner.marked(op, line, end),
    }
}

/// `left op right`, and `left |> f(...)`, which is a call.
pub(crate) fn infix(op: &[u8], left: Expr, right: Expr) -> Expr {
    if op == b"|>" && right.path().is_some() {
        let end = right.end;
        return Expr::call(right, vec![left], end);
    }
    Expr::infix(left, right)
}

/// `target = value`
pub(crate) fn assign(op: &[u8], target: Expr, value: Expr) -> Expr {
    Expr::assign(op, stored(target), value)
}

/// What `[a, 'b' => c]` stores into: the values in it, without their keys.
fn stored(target: Expr) -> Expr {
    let (line, end) = (target.line, target.end);
    match target.node {
        Node::Merge(items) => Expr::new(Node::Merge(items.into_iter().map(stored).collect()), line, end),
        Node::Pair(_, value) => stored(*value),
        node => Expr { node, ..target },
    }
}

/// The class a type names, if it is one: `A` for `?A`, `A|null`, and unions
/// that name one class alongside basic types such as `A|array|string`.
fn class_of(of: &[u8]) -> Option<String> {
    let owned;
    let of: &str = match std::str::from_utf8(of) {
        Ok(text) => text,
        Err(_) => {
            owned = String::from_utf8_lossy(of);
            &owned
        }
    };
    let mut parts = of
        .split('|')
        .map(|part| part.trim().trim_start_matches('?'))
        .filter(|part| !part.is_empty() && !BASIC.iter().any(|word| part.eq_ignore_ascii_case(word)));
    let class = parts.next().filter(|_| parts.next().is_none())?;
    let named = class.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'\\' | 128..));
    (named && !class.is_empty()).then(|| class.to_string())
}

fn kind(of: &[u8], line: u32) -> Expr {
    class_of(of).map_or_else(|| Expr::nothing(line, line), |class| name(class.as_bytes(), line))
}

/// The name of a parameter, a property or a constant.
pub(crate) fn declared(word: &[u8], line: u32) -> Expr {
    Expr::declared(word.strip_prefix(b"$").unwrap_or(word), line)
}

/// `of $word`
pub(crate) fn typed(of: &[u8], word: Option<&[u8]>, line: u32, at: u32) -> Expr {
    match word {
        Some(word) => Expr::typed(kind(of, line), word.strip_prefix(b"$").unwrap_or(word), at),
        None => Expr::nothing(line, at),
    }
}

/// `a: value` in a call.
pub(crate) fn argument(key: &[u8], value: Option<Expr>, line: u32) -> Expr {
    let key = Expr::declared(key.strip_suffix(b":").unwrap_or(key).trim_ascii(), line);
    Expr::pair(key, value.unwrap_or_else(|| Expr::nothing(line, line)))
}

/// Whether what follows `modifiers` can be used from anywhere.
pub(crate) fn is_shown(modifiers: &[&[u8]]) -> bool {
    !modifiers.iter().any(|word| word.eq_ignore_ascii_case(b"private") || word.eq_ignore_ascii_case(b"protected"))
}

/// A parameter and what stands before it. One of a constructor with a
/// visibility is a field as well.
pub(crate) fn parameter(modifiers: &[&[u8]], param: Expr) -> Expr {
    let words: [&[u8]; 4] = [b"public", b"protected", b"private", b"readonly"];
    let is_field = |word: &&[u8]| words.iter().any(|field| word.split(|byte| *byte == b'(').next().unwrap_or(word).eq_ignore_ascii_case(field));
    Expr { shown: modifiers.iter().any(is_field), ..param }
}

/// What a function does.
pub(crate) enum Code {
    Block(Vec<Expr>),
    /// `=> a`
    Value(Expr),
}

/// `function name(params): ret { ... }`, and `fn (params) => a` without a name.
pub(crate) fn routine(
    word: Option<&[u8]>,
    params: Vec<Expr>,
    ret: Option<&[u8]>,
    code: Option<Code>,
    line: u32,
    end: u32,
) -> Expr {
    let (body, silent) = match code {
        Some(Code::Block(items)) => (items, true),
        Some(Code::Value(value)) => (vec![value], false),
        None => (Vec::new(), true),
    };
    let fn_name = word.map(text);
    let func = Expr::new(Node::Routine(Box::new(Routine { name: fn_name.clone(), params, body, silent })), line, end);
    if let (Some(fn_name), Some(ret)) = (fn_name, ret.and_then(class_of)) {
        if !fn_name.is_empty() {
            let decl = Expr::new(
                Node::Declared(Some(Box::new(name(ret.as_bytes(), line))), format!("returns {fn_name}")),
                line,
                line,
            );
            return Expr::new(Node::Body(vec![decl, func]), line, end);
        }
    }
    func
}

/// Marks a routine expression as public (`shown = true`), even when wrapped in
/// a `[returns-decl, routine]` body.
pub(crate) fn mark_shown(mut expr: Expr, public: bool) -> Expr {
    if !public {
        return expr;
    }
    match &mut expr.node {
        Node::Routine(_) => expr.shown = true,
        Node::Body(items) if items.len() == 2 => {
            if let Node::Declared(_, ref name) = items[0].node {
                if name.starts_with("returns ") && matches!(items[1].node, Node::Routine(_)) {
                    items[1].shown = true;
                }
            }
        }
        _ => {}
    }
    expr
}

/// `get => a;`, `set(A $value) { ... }`
pub(crate) struct Hook<'a> {
    pub word: &'a [u8],
    pub params: Vec<Expr>,
    pub code: Option<Code>,
    pub line: u32,
    pub end: u32,
}

/// `$a = b, $c { get => d; }`
pub(crate) fn property(mut items: Vec<Expr>, hooks: Vec<Hook>, line: u32, end: u32) -> Expr {
    hooked(&mut items, hooks);
    Expr::list(items, true, line, end)
}

/// The hooks of the last of `items`: each is a function with the name of its
/// property. What `set` has as its value is what the property gets.
pub(crate) fn hooked(items: &mut Vec<Expr>, hooks: Vec<Hook>) {
    let mut names = Vec::new();
    items.last().into_iter().for_each(|item| item.names(&mut names));
    let word = names.pop().unwrap_or_default();
    for Hook { word: of, params, code, line, end } in hooks {
        let code = match code {
            Some(Code::Value(value)) if of.eq_ignore_ascii_case(b"set") => {
                let field = Expr::member(name(b"$this", line), word.as_bytes(), line);
                Some(Code::Block(vec![Expr::assign(b"=", field, value)]))
            }
            code => code,
        };
        items.push(Expr { shown: true, ..routine(Some(word.as_bytes()), params, None, code, line, end) });
    }
}

/// `class name extends bases { body }`
pub(crate) fn header(word: Option<&[u8]>, bases: Vec<Expr>, body: Vec<Expr>) -> Node {
    Node::Type(Box::new(Type { name: Some(word.map(text).unwrap_or_default()), bases, body }))
}

/// `case A = value` in an `enum`.
pub(crate) fn item(word: &[u8], value: Option<Expr>, line: u32) -> Expr {
    let item = Expr::declared(word, line);
    match value {
        Some(value) => Expr::assign(b"=", item, value),
        None => item,
    }
}

/// What a call names. `$a(b)` calls what the variable holds and not a function
/// `a`, so it keeps its `$`.
pub(crate) fn callee(of: Expr, is_variable: bool) -> Expr {
    match of.node {
        Node::Name(name) if is_variable => Expr { node: Node::Name(format!("${name}")), ..of },
        node => Expr { node, ..of },
    }
}

/// `new callee(args)`
pub(crate) fn made(callee: Expr, args: Vec<Expr>, line: u32, end: u32) -> Expr {
    Expr { line, ..Expr::call(callee, args, end) }
}

/// `source` without its comments.
fn bare(source: &[u8]) -> String {
    if !source.contains(&b'/') && !source.contains(&b'#') {
        return text(source);
    }
    let (source, mut found, mut at) = (text(source), String::with_capacity(source.len()), 0);
    while let Some(first) = source[at..].chars().next() {
        let rest = &source[at..];
        at += match first {
            '/' if rest.starts_with("/*") => rest.find("*/").map_or(rest.len(), |end| end + 2),
            '/' | '#' => rest.find('\n').unwrap_or(rest.len()),
            _ => {
                found.push(first);
                first.len_utf8()
            }
        };
    }
    found
}

/// `use A\B, C\D as E`, `use function A\{b, c as d}`
pub(crate) fn imported(source: &[u8]) -> Node {
    let source = bare(source);
    let names = |names: &str| {
        let mut words = names.split_whitespace().filter(|word| !["use", "function", "const"].iter().any(|kind| word.eq_ignore_ascii_case(kind)));
        let path = words.next().map(dotted).unwrap_or_default();
        let alias = words.nth(1).map(str::to_string);
        (path, alias)
    };
    let mut found = Vec::new();
    let mut add = |path: String, alias: Option<String>| {
        let (of, name) = path.rsplit_once('.').unwrap_or(("", &path));
        if !name.is_empty() {
            let alias = alias.unwrap_or_else(|| name.to_string());
            found.push(Module { path: of.to_string(), alias, name: name.to_string(), open: false, shown: false });
        }
    };
    match source.split_once('{') {
        Some((of, items)) => {
            let (of, _) = names(of);
            for item in items.split(['}', ';']).next().unwrap_or_default().split(',') {
                let (path, alias) = names(item);
                if !path.is_empty() {
                    add(format!("{of}.{path}").trim_start_matches('.').to_string(), alias);
                }
            }
        }
        None => source.split(',').map(names).for_each(|(path, alias)| add(path, alias)),
    }
    Node::Import(found)
}

fn opened(path: String) -> Module {
    Module { path, open: true, ..Module::default() }
}

/// `namespace A\B` or `namespace { ... }`: what else is declared in it goes by
/// its own name. It has an alias, as a file that is included has not; a global
/// `namespace {` block resets the namespace to `""` with alias `"\\"`.
pub(crate) fn namespace(source: &[u8], line: u32) -> Expr {
    let source = String::from_utf8_lossy(source);
    let path = source.split_once(char::is_whitespace).map(|(_, path)| dotted(path)).unwrap_or_default();
    let alias = if path.is_empty() { "\\".to_string() } else { path.clone() };
    Expr::new(Node::Import(vec![Module { alias, ..opened(path) }]), line, line)
}

/// `use A, B { ... }` in a type.
pub(crate) fn traits(source: &[u8]) -> Node {
    let source = bare(source);
    let names = source.split('{').next().unwrap_or_default();
    let names = names.split_once(char::is_whitespace).map_or("", |(_, names)| names);
    Node::Import(names.split(',').map(dotted).filter(|name| !name.is_empty()).map(opened).collect())
}

/// The path that `expr` is, where that can be read off: `'a.php'`, `__DIR__ .
/// '/a.php'`, `dirname(__FILE__) . '/a.php'`.
fn file_of(expr: &Expr) -> Option<String> {
    match &expr.node {
        Node::Text(text) => Some(text.clone()),
        Node::Name(name) if name.eq_ignore_ascii_case("__DIR__") => Some(".".to_string()),
        Node::Call(callee, args) if callee.path().is_some_and(|name| name.eq_ignore_ascii_case("dirname")) => match args.as_slice() {
            [Expr { node: Node::Name(name), .. }] if name.eq_ignore_ascii_case("__FILE__") => Some(".".to_string()),
            [of] => file_of(of).filter(|of| of.ends_with('.')).map(|of| if of == "." { "..".to_string() } else { format!("{of}/..") }),
            _ => None,
        },
        Node::Merge(items) if !items.is_empty() => items.iter().map(file_of).collect(),
        _ => None,
    }
}

/// `require value`: what the file declares can be used here.
pub(crate) fn included(value: Option<Expr>, line: u32, end: u32) -> Expr {
    let Some(value) = value else { return Expr::nothing(line, end) };
    let node = match file_of(&value) {
        Some(path) if path.contains('.') && !path.ends_with(['.', '/']) => Node::Import(vec![opened(path)]),
        _ => Node::Merge(vec![value]),
    };
    Expr::new(node, line, end)
}

/// `if (a) b; else if (c) d; else e;`: the arms of an `if` in an `else` are
/// those of the one around it.
pub(crate) fn branches(mut arms: Vec<(Option<Expr>, Expr)>) -> Node {
    match arms.pop() {
        Some((None, Expr { node: Node::Branch(inner), .. })) if !arms.is_empty() => arms.extend(inner),
        last => arms.extend(last),
    }
    Node::Branch(arms)
}

/// `foreach (list as key => value) body`
pub(crate) fn walked(list: Vec<Expr>, targets: Vec<Expr>, body: Expr, line: u32) -> Node {
    let mut head = Vec::new();
    for target in targets {
        match target.node {
            Node::Pair(key, value) => head.extend([stored(*key), stored(*value)]),
            node => head.push(stored(Expr { node, ..target })),
        }
    }
    let count = head.len();
    head.extend(list);
    Expr::walked(head, count, body, line)
}

/// One arm of a `match`: what it is compared with, which `default` has none of,
/// and its value.
pub(crate) struct Arm {
    pub tests: Vec<Expr>,
    pub value: Expr,
}

/// `match (of) { a, b => c, default => d }`
pub(crate) fn matched(of: Expr, arms: Vec<Arm>, line: u32, end: u32) -> Expr {
    let arms = arms.into_iter().map(|Arm { tests, value }| {
        let at = tests.first().map_or(value.line, |test| test.line);
        ((!tests.is_empty()).then(|| Expr::new(Node::Merge(tests), at, at)), value)
    });
    let arms = Expr::new(Node::Branch(arms.collect()), line, end);
    Expr::body(vec![Expr::new(Node::Merge(vec![of]), line, line), arms], line, end)
}

/// `catch (A $name) { ... }`
pub(crate) fn handler(head: Vec<Expr>, body: Expr) -> (Option<String>, Expr) {
    let (line, end) = (body.line, body.end);
    let mut names = Vec::new();
    head.iter().for_each(|item| item.names(&mut names));
    (names.into_iter().next(), Expr::body(head.into_iter().chain([body]).collect(), line, end))
}

/// `throw a`: no function results in it.
pub(crate) fn thrown(value: Option<Expr>, line: u32, end: u32) -> Expr {
    Expr::body(vec![Expr::new(Node::Merge(value.into_iter().collect()), line, end), Expr::nothing(end, end)], line, end)
}
