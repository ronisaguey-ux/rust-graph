//! Where each Swift token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Swift token is depends on what stands around it: a line ends a
//! statement or goes on in the next, `{` opens statements, a type, accessors or
//! a closure, `a:` names an argument or a parameter, and most of the words that
//! begin a declaration are names elsewhere. The cutter has the whole file with
//! its brackets paired, so it looks at what follows and decides each of these
//! once. Neither reader has to, and both cut a file at the same places.
//!
//! What names nothing that runs is one token: a type with its arguments, `: T`,
//! `-> T`, `as T`, the bounds of a generic, an import, a `typealias`.

use super::swift_scan::{level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A `;`, or the end of a line that ends a statement.
    End,
    /// Also `#name`.
    Name,
    /// A number, `nil`, `_`, a type as a value, a jump: names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    Keyword,
    /// An `if`, a `switch` or a `do` that is a value.
    Inline,
    Import,
    /// `typealias`, `associatedtype`, `operator`, `precedencegroup`.
    Alias,
    /// `static`, `private(set)`, the `let` of a pattern, `async throws`.
    Modifier,
    /// `@A.b`, and `@objc(a)`, whose arguments are no values.
    Attribute,
    /// `a:` before an argument or a closure after a call.
    Label,
    /// What a type extends, and what a case of an `enum` holds.
    Type,
    /// `: T`
    Kind,
    /// `-> T`
    Result,
    /// `<T: A>` and `where T: A` in a declaration.
    Bounds,
    /// The name of a variable, a parameter or a type.
    Declared,
    /// The name of a function, an operator, `init`, `subscript`.
    Routine,
    /// A case of an `enum`.
    Item,
    /// `get`, `didSet`
    Accessor,
    /// `.a` without anything before the dot.
    Implicit,
    /// `\A.b`
    KeyPath,
    /// `#selector(a.b(_:))`
    Selector,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// After a `case`, and before what a type extends.
    Colon,
    /// Between a key and its value.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    /// The `in` of a `for` and of a closure.
    In,
    Where,
    Assign,
    Infix(Level),
    /// An operator before a value, also `try` and `await`.
    Prefix,
    /// `a!`, `as T`, `is T`, `f<T>`, `f(_:)`
    Postfix,
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    /// The arguments of an attribute.
    Given,
    List,
    Index,
    /// The parameters of a function or a closure, and what an `enum` case holds.
    Params,
    Block,
    /// The body of a type.
    Members,
    /// The body of a variable that has `get`, `didSet` or the like.
    Accessors,
    Closure,
    /// A closure that names what it captures or takes.
    Taking,
    Captures,
    /// `\(a)`
    Code,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What the statement being read has begun with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Plain,
    /// After the name of a function or an accessor, before its body.
    Signature,
    /// After `class` and its like, before the body.
    Header,
    /// After `if` and its like, before the block.
    Head,
    /// After `guard`, before `else`: any `{` is a closure.
    Guard,
    /// After `let` and `var`.
    Binding,
    /// The cases of an `enum`.
    Items,
    /// The `case` of a `switch`.
    Case,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement, a parameter or an argument begins here.
    start: bool,
    mode: Mode,
    /// A name that stands alone is declared: after `let`, or in `for a in b`.
    binds: bool,
    /// What `binds` is again after a comma.
    rebinds: bool,
    /// The variable being declared has got its value.
    valued: bool,
    /// The body of an `enum`.
    items: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The `in` of a closure.
    turn: Option<usize>,
}

impl Frame {
    fn new(bracket: Bracket, open: usize) -> Frame {
        Frame {
            bracket,
            open,
            start: true,
            mode: Mode::Plain,
            binds: false,
            rebinds: false,
            valued: false,
            items: false,
            choices: 0,
            turn: None,
        }
    }

    /// The next statement begins.
    fn begin(&mut self) {
        (self.start, self.mode, self.choices) = (true, Mode::Plain, 0);
        (self.binds, self.valued) = (false, false);
    }

    fn holds_statements(&self) -> bool {
        self.turn.is_none()
            && matches!(self.bracket, Bracket::Block | Bracket::Members | Bracket::Accessors | Bracket::Closure | Bracket::Taking)
    }
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    /// True for the first token of a line.
    fresh: Vec<bool>,
    /// True for a word that stands before a declaration.
    modifies: Vec<bool>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// A line that ends here ends the statement.
    done: bool,
    /// The `while` after each `repeat { ... }`.
    untils: Vec<usize>,
    /// The next token names what is declared.
    names: Option<Class>,
    /// The next bracket opens the body of a type, and of an `enum` or not.
    items: bool,
    found: Vec<Token>,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let (mut code, mut gaps, mut fresh, mut line) = (Vec::new(), Vec::new(), Vec::new(), true);
    for token in scan(src) {
        if matches!(token.sort, Sort::Blank | Sort::Comment) {
            line |= token.sort == Sort::Blank && src[token.start..token.end].contains(&b'\n');
            gaps.push(token);
        } else {
            code.push(token);
            fresh.push(std::mem::take(&mut line));
        }
    }
    let mates = pairs(src, &code);
    let mut cutter = Cutter {
        src,
        code,
        mates,
        fresh,
        modifies: Vec::new(),
        frames: vec![Frame::new(Bracket::Block, usize::MAX)],
        last: Class::End,
        operand: false,
        done: false,
        untils: Vec::new(),
        names: None,
        items: false,
        found: Vec::new(),
    };
    cutter.modifies = vec![false; cutter.code.len()];
    for index in (0..cutter.code.len()).rev() {
        cutter.modifies[index] = cutter.modifier(index);
    }
    let (mut index, mut ends) = (0, Vec::new());
    while index < cutter.code.len() {
        if cutter.breaks(index) {
            ends.push(cutter.code[index].start);
            cutter.top().begin();
            (cutter.operand, cutter.done, cutter.names, cutter.last) = (false, false, None, Class::End);
        }
        let (class, count) = cutter.class(index);
        let count = count.clamp(1, cutter.code.len() - index);
        let end = cutter.code[index + count - 1].end;
        cutter.found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index, index + count);
        index += count;
    }
    join(src, cutter.found, gaps, ends)
}

/// The tokens with what stands between them. `ends` are the tokens before which
/// a line ends the statement.
fn join(src: &[u8], found: Vec<Token>, gaps: Vec<Raw>, ends: Vec<usize>) -> Vec<Token> {
    let (mut all, mut gaps, mut ends) = (Vec::new(), gaps.into_iter().peekable(), ends.into_iter().peekable());
    for token in found {
        let mut ended = ends.next_if_eq(&token.start).is_none();
        while let Some(gap) = gaps.next_if(|gap| gap.start < token.end) {
            // A comment in `[A, /* b */ B]` is part of that token.
            if gap.start < token.start {
                let class = match gap.sort {
                    Sort::Comment => Class::Comment,
                    _ if !ended && src[gap.start..gap.end].contains(&b'\n') => Class::End,
                    _ => Class::Blank,
                };
                ended |= class == Class::End;
                all.push(Token { class, start: gap.start, end: gap.end });
            }
        }
        all.push(token);
    }
    all.extend(gaps.map(|gap| {
        let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
        Token { class, start: gap.start, end: gap.end }
    }));
    all
}

/// The words before a declaration.
fn is_modifier(word: &[u8]) -> bool {
    matches!(
        word,
        b"public" | b"private" | b"internal" | b"fileprivate" | b"open" | b"package" | b"static" | b"class" | b"final" | b"override"
            | b"mutating" | b"nonmutating" | b"lazy" | b"weak" | b"unowned" | b"required" | b"convenience" | b"optional" | b"dynamic"
            | b"indirect" | b"prefix" | b"postfix" | b"infix" | b"nonisolated" | b"isolated" | b"distributed" | b"async" | b"borrowing"
            | b"consuming" | b"__consuming" | b"_const" | b"_local"
    )
}

/// The words a declaration begins with.
fn is_declaration(word: &[u8]) -> bool {
    matches!(
        word,
        b"let" | b"var" | b"func" | b"class" | b"struct" | b"enum" | b"protocol" | b"extension" | b"init" | b"deinit" | b"subscript"
            | b"typealias" | b"associatedtype" | b"operator" | b"precedencegroup" | b"import" | b"case"
    )
}

/// The words of a statement that are never names.
fn is_statement(word: &[u8]) -> bool {
    matches!(
        word,
        b"if" | b"else" | b"guard" | b"while" | b"for" | b"repeat" | b"switch" | b"case" | b"default" | b"do" | b"catch" | b"defer"
            | b"return" | b"throw" | b"break" | b"continue" | b"fallthrough"
    )
}

/// The words that are no names.
fn is_reserved(word: &[u8]) -> bool {
    is_statement(word)
        || matches!(
            word,
            b"let" | b"var" | b"func" | b"struct" | b"enum" | b"protocol" | b"extension" | b"class" | b"import" | b"typealias" | b"in"
                | b"is" | b"as" | b"where" | b"try" | b"throws" | b"rethrows" | b"nil" | b"true" | b"false" | b"inout"
        )
}

/// The words that say what a function does besides its result.
fn is_effect(word: &[u8]) -> bool {
    matches!(word, b"async" | b"throws" | b"rethrows" | b"reasync")
}

/// The words before a type.
fn qualifies(word: &[u8]) -> bool {
    matches!(
        word,
        b"inout" | b"some" | b"any" | b"borrowing" | b"consuming" | b"__owned" | b"__shared" | b"isolated" | b"sending" | b"each"
            | b"repeat" | b"nonisolated" | b"_const"
    )
}

fn is_accessor(word: &[u8]) -> bool {
    matches!(
        word,
        b"get" | b"set" | b"willSet" | b"didSet" | b"_read" | b"_modify" | b"read" | b"modify" | b"init" | b"unsafeAddress"
            | b"unsafeMutableAddress"
    )
}
