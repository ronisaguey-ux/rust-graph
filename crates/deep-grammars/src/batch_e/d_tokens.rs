//! Where each D token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a D token is depends on what stands around it: `a * b;` declares `b`
//! and `f(a * b)` multiplies, `{` opens statements, fields or a function
//! without a name, `(` parameters or arguments, `in` a contract, an operator or
//! a parameter. The cutter has the whole file with its brackets paired, so it
//! looks at what follows and decides each of these once. Neither reader has to,
//! and both cut a file at the same places.
//!
//! What the compiler asks about types and never runs is one token: `is(...)`,
//! `typeof(...)`, `__traits(...)`, `cast(...)`, an attribute with its arguments.

use super::d_scan::{level, next, pairs, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    Name,
    /// A number, a basic type, `null`, a jump, an `asm` block, and a word such
    /// as `assert` that is called and names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    Keyword,
    /// `static`, `@safe`, `extern(C)`: what stands before a declaration or
    /// after its parameters. Also a label.
    Attribute,
    /// `version(A)`, `debug`: the statement after it may have an `else`.
    Condition,
    /// A name that is declared, without a type before it.
    Declared,
    /// A name that is declared, after its type.
    Typed,
    /// The name of a function: `this(`, `auto f(`.
    Routine,
    /// The name of a function, after the type it returns.
    TypedRoutine,
    /// The `a` of `a => b`.
    Parameter,
    Open(Bracket),
    Close(Bracket),
    Comma,
    Semicolon,
    /// After a `case` or an attribute, before bases or imported names.
    Colon,
    /// Between a name and its value or its type, in a bracket.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    Arrow,
    Assign,
    Infix(Level),
    /// An operator before a value, `cast(T)`, and the qualifier of a type.
    Prefix,
    New,
    /// The `class` of `new class { ... }`.
    NewClass,
    /// `++`, the `*` of a pointer, the `...` after a name and the `pure` of
    /// `int() pure`.
    Postfix,
    Dot,
    /// The `!` before the arguments of a template.
    Bang,
    /// The `delegate` of `int delegate(int)`.
    FunctionType,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    /// `a!(b)`
    Template,
    Array,
    Index,
    /// The parameters of a function, of its type, of a template or of a type.
    Params,
    /// The parameters of a function without a name.
    Lambda,
    /// What a statement tests, goes through or catches.
    Head,
    Block,
    /// The body of a function without a name.
    Body,
    /// The values of an `enum`.
    Members,
    /// The statements of an `in` or an `out`.
    Contract,
    /// `{a: 1, b: 2}`
    Fields,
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
    /// After the name of a function, before its body.
    Signature,
    /// After `struct` and its like, before the body.
    Header,
    /// After an `enum` that has members.
    Values,
    Case,
    Import,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement, a parameter or a condition begins here.
    start: bool,
    mode: Mode,
    /// The statements are the body of a function.
    runs: bool,
    /// A name that stands alone is declared: `(a, b) => c`, `foreach (a; b)`.
    lone: bool,
    /// The statement declares, so a name after a comma is declared too.
    declares: bool,
    /// The attributes read may stand instead of a type: `auto a`.
    storage: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The name that is declared, and how.
    name: Option<(usize, Class)>,
    /// `new class {`: a type in an expression.
    nested: bool,
}

impl Frame {
    fn new(bracket: Bracket, open: usize, runs: bool) -> Frame {
        let start = matches!(bracket, Bracket::Block | Bracket::Body | Bracket::Contract)
            || matches!(bracket, Bracket::Params | Bracket::Lambda | Bracket::Head | Bracket::Members);
        let lone = bracket == Bracket::Lambda;
        let (mode, declares, storage) = (Mode::Plain, false, false);
        Frame { bracket, open, start, mode, runs, lone, declares, storage, choices: 0, name: None, nested: false }
    }

    /// The next statement or the next item begins.
    fn begin(&mut self) {
        (self.start, self.mode) = (true, Mode::Plain);
        (self.declares, self.storage, self.nested) = (false, false, false);
        (self.choices, self.name) = (0, None);
    }

    fn holds_statements(&self) -> bool {
        matches!(self.bracket, Bracket::Block | Bracket::Body | Bracket::Contract)
    }
}

fn trivia(gap: Raw) -> Token {
    let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
    Token { class, start: gap.start, end: gap.end }
}

fn is_basic(word: &[u8]) -> bool {
    matches!(
        word,
        b"void" | b"bool" | b"byte" | b"ubyte" | b"short" | b"ushort" | b"int" | b"uint" | b"long" | b"ulong" | b"cent" | b"ucent"
            | b"char" | b"wchar" | b"dchar" | b"float" | b"double" | b"real" | b"ifloat" | b"idouble" | b"ireal" | b"cfloat"
            | b"cdouble" | b"creal"
    )
}

/// What the compiler knows and no declaration names.
fn is_known(word: &[u8]) -> bool {
    matches!(
        word,
        b"true" | b"false" | b"null" | b"__FILE__" | b"__FILE_FULL_PATH__" | b"__LINE__" | b"__MODULE__" | b"__FUNCTION__"
            | b"__PRETTY_FUNCTION__" | b"__DATE__" | b"__TIME__" | b"__TIMESTAMP__" | b"__VENDOR__" | b"__VERSION__"
    )
}

/// The qualifiers that a type may have in brackets: `const(T)`.
fn is_qualifier(word: &[u8]) -> bool {
    matches!(word, b"const" | b"immutable" | b"shared" | b"inout")
}

fn is_storage(word: &[u8]) -> bool {
    is_qualifier(word)
        || matches!(
            word,
            b"private" | b"protected" | b"public" | b"package" | b"export" | b"static" | b"final" | b"abstract" | b"override"
                | b"auto" | b"ref" | b"scope" | b"extern" | b"align" | b"deprecated" | b"pragma" | b"nothrow" | b"pure" | b"lazy"
                | b"__gshared" | b"synchronized" | b"alias" | b"enum" | b"throw"
        )
}

/// The words that are no names.
fn is_reserved(word: &[u8]) -> bool {
    is_basic(word)
        || is_known(word)
        || is_storage(word)
        || is_statement(word)
        || matches!(
            word,
            b"module" | b"import" | b"struct" | b"class" | b"interface" | b"union" | b"template" | b"mixin" | b"else" | b"catch"
                | b"finally" | b"case" | b"default" | b"in" | b"out" | b"is" | b"new" | b"delete" | b"cast" | b"typeof" | b"typeid"
                | b"__traits" | b"__vector" | b"function" | b"delegate" | b"this" | b"super" | b"assert" | b"invariant" | b"unittest"
                | b"__parameters"
        )
}

/// The words only a statement begins with.
fn is_statement(word: &[u8]) -> bool {
    matches!(
        word,
        b"if" | b"while" | b"do" | b"for" | b"foreach" | b"foreach_reverse" | b"switch" | b"with" | b"try" | b"return" | b"goto"
            | b"break" | b"continue" | b"asm" | b"version" | b"debug" | b"throw"
    )
}
