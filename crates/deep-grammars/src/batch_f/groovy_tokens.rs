//! Where each Groovy token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Groovy token is depends on what stands around it: a line ends a
//! statement or goes on in the next, `a b` calls `a` and `A b` declares `b`,
//! `{` opens statements, a type or a closure, `[` a list or an index. The
//! cutter has the whole file with its brackets paired, so it looks at what
//! follows and decides each of these once. Neither reader has to, and both cut a
//! file at the same places.
//!
//! What names nothing that runs is one token: a type with its arguments, `as T`,
//! a cast, a label, `throws A, B`, an import.

use super::groovy_scan::{level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A `;`, or the end of a line that ends a statement.
    End,
    Name,
    /// The `a` of `a: b`, and of `a = b` in an annotation.
    Key,
    /// A number, `null`, a basic type, a jump: names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a.b`
    Reference,
    Keyword,
    Package,
    Import,
    /// `static`, `def`, `throws A`: what stands before a declaration or after
    /// its parameters.
    Modifier,
    Label,
    /// `@A.B`
    Annotation,
    /// Before the name it declares, after `new`, and what a type extends.
    Type,
    /// The name of a variable, a parameter or a type.
    Declared,
    /// The name of a method.
    Routine,
    /// A value of an `enum`.
    Item,
    /// The `a` of `a b, c`: what follows are its arguments.
    Caller,
    /// The `c` of `a(b) c d`, a method of what stands before it.
    Link,
    /// The `c` of `a b c d`.
    Chain,
    /// The `a` of `a -> b`.
    Parameter,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// After a `case`, in an `assert`, and the `in` of a `for`.
    Colon,
    /// Between a key and its value.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    Arrow,
    Assign,
    Infix(Level),
    /// An operator before a value, also a cast.
    Prefix,
    /// `++`, `as T`, `instanceof T`
    Postfix,
    /// What stands before a member: `.`, `?.`, `*.`, `.&`, `::`.
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    /// The arguments of an annotation.
    Given,
    List,
    Index,
    /// The parameters of a method, of a record or of a lambda.
    Params,
    /// What a statement tests, goes through or catches.
    Head,
    Block,
    /// The body of a type.
    Members,
    /// The body of a type without a name, and of a value of an `enum`.
    Nested,
    Closure,
    /// A closure that names its parameters.
    Taking,
    /// `${a}`
    Code,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What the statement being read has begun with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Plain,
    /// After the name of a method, before its body.
    Signature,
    /// After `class` and its like, before the body.
    Header,
    Case,
    Assert,
    /// The `while` after the body of a `do`.
    Until,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement or a parameter begins here.
    start: bool,
    mode: Mode,
    /// A modifier has been read, so a name may be declared without a type.
    storage: bool,
    /// A name that stands alone is declared: `(a, b) -> c`, `catch (a)`.
    lone: bool,
    /// The statement declares, so a name after a comma is declared too.
    declares: bool,
    /// The arguments of a call without brackets are being read.
    command: bool,
    /// The values of an `enum` are being read.
    values: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The name that is declared, and how.
    name: Option<(usize, Class)>,
    /// The `in` or the `:` of a `for`, the `->` of a closure.
    turn: Option<usize>,
}

impl Frame {
    fn new(bracket: Bracket, open: usize) -> Frame {
        Frame {
            bracket,
            open,
            start: !matches!(bracket, Bracket::Group | Bracket::Call | Bracket::Given | Bracket::List | Bracket::Index),
            mode: Mode::Plain,
            storage: false,
            lone: matches!(bracket, Bracket::Params | Bracket::Taking),
            declares: false,
            command: false,
            values: false,
            choices: 0,
            name: None,
            turn: None,
        }
    }

    /// The next statement or the next parameter begins.
    fn begin(&mut self) {
        (self.start, self.mode, self.name, self.choices) = (true, Mode::Plain, None, 0);
        (self.storage, self.declares, self.command) = (false, false, false);
    }

    fn holds_statements(&self) -> bool {
        let takes = self.bracket == Bracket::Taking && self.turn.is_none();
        takes || matches!(self.bracket, Bracket::Block | Bracket::Members | Bracket::Nested | Bracket::Closure | Bracket::Code)
    }

    fn holds_members(&self) -> bool {
        matches!(self.bracket, Bracket::Members | Bracket::Nested)
    }
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    /// The index after the arguments of a type, at each `<` that opens some.
    generics: Vec<Option<usize>>,
    /// True for the first token of a line.
    fresh: Vec<bool>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// A line that ends here ends the statement.
    done: bool,
    /// What the next `(` opens, if a word has decided that.
    head: Option<Bracket>,
    /// The `{` of a type without a name, after the arguments of its `new`.
    nested: Option<usize>,
    /// The `while` after each `do { ... }`.
    untils: Vec<usize>,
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
        generics: vec![None; code.len()],
        code,
        mates,
        fresh,
        frames: vec![Frame::new(Bracket::Block, usize::MAX)],
        last: Class::End,
        operand: false,
        done: false,
        head: None,
        nested: None,
        untils: Vec::new(),
        found: Vec::new(),
    };
    cutter.pair_generics();
    let (mut index, mut ends) = (0, Vec::new());
    while index < cutter.code.len() {
        if cutter.breaks(index) {
            ends.push(cutter.code[index].start);
            cutter.top().values = false;
            cutter.top().begin();
            (cutter.operand, cutter.last) = (false, Class::End);
        }
        let (class, count) = cutter.class(index);
        let count = count.clamp(1, cutter.code.len() - index);
        let end = cutter.code[index + count - 1].end;
        cutter.found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index);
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
            // A comment in `Map<A, /* b */ B>` is part of that token.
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

fn is_basic(word: &[u8]) -> bool {
    matches!(
        word,
        b"void" | b"boolean" | b"byte" | b"char" | b"short" | b"int" | b"long" | b"float" | b"double"
    )
}

fn is_known(word: &[u8]) -> bool {
    matches!(word, b"true" | b"false" | b"null")
}

fn is_modifier(word: &[u8]) -> bool {
    matches!(
        word,
        b"def" | b"private" | b"protected" | b"public" | b"static" | b"final" | b"abstract" | b"synchronized" | b"transient"
            | b"volatile" | b"native" | b"strictfp" | b"default"
    )
}

/// The words between two values.
fn is_infix(word: &[u8]) -> bool {
    matches!(word, b"in" | b"as" | b"instanceof")
}

/// The words only a statement begins with, or a part of one.
fn is_statement(word: &[u8]) -> bool {
    matches!(
        word,
        b"package" | b"import" | b"class" | b"interface" | b"enum" | b"if" | b"else" | b"while" | b"do" | b"for" | b"case" | b"try"
            | b"catch" | b"finally" | b"return" | b"throw" | b"break" | b"continue" | b"assert" | b"extends" | b"implements"
            | b"throws"
    )
}

/// The words that are no names.
fn is_reserved(word: &[u8]) -> bool {
    is_basic(word)
        || is_known(word)
        || is_modifier(word)
        || is_infix(word)
        || is_statement(word)
        || matches!(word, b"switch" | b"new" | b"this" | b"super")
}

/// The operators that a member follows.
fn is_dot(op: &[u8]) -> bool {
    matches!(op, b"." | b"?." | b"??." | b"*." | b"*?." | b".&" | b".@" | b"?.@" | b"::")
}

