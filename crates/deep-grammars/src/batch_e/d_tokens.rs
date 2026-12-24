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

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    /// The first `;` from each token on outside a bracket, or the end of the
    /// bracket around it.
    ends: Vec<usize>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// Parameters have been read, so attributes may follow.
    trailing: bool,
    /// What the next `(` opens, if a word has decided that.
    head: Option<Bracket>,
    /// An `in` or an `out` waits for its statements.
    contract: bool,
    found: Vec<Token>,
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

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn top(&mut self) -> &mut Frame {
        // The frame of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    fn is_name(&self, index: usize) -> bool {
        self.code.get(index).is_some_and(|token| token.sort == Sort::Word) && !is_reserved(self.text(index))
    }

    /// The index after the bracket at `index`, or `index` if none opens there.
    fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |mate| if *mate > index { mate + 1 } else { index })
    }

    /// The index after the arguments at `index`, or `index` if there are none.
    fn arguments(&self, index: usize) -> usize {
        if self.text(index) == b"(" { self.past(index) } else { index }
    }

    /// The end of the attribute at `index`, with its arguments.
    fn attribute(&self, index: usize) -> Option<usize> {
        let after = index + 1;
        Some(match self.text(index) {
            b"@" if self.text(after) == b"(" => self.past(after),
            b"@" => {
                let mut end = self.instance(after + 1);
                while self.text(end) == b"." {
                    end = self.instance(end + 2);
                }
                // `@safe (a) => a` hands nothing to `@safe`.
                let plain = matches!(self.text(after), b"safe" | b"trusted" | b"system" | b"nogc" | b"property" | b"disable");
                if plain { end } else { self.arguments(end) }
            }
            word if is_qualifier(word) && self.text(after) == b"(" => return None,
            b"scope" if matches!(self.text(after + 1), b"exit" | b"success" | b"failure") => self.past(after),
            b"extern" | b"align" | b"package" | b"deprecated" | b"pragma" if self.text(after) == b"(" => self.past(after),
            b"synchronized" if self.text(after) == b"(" => return None,
            b"throw" => return None,
            word if is_storage(word) => after,
            _ => return None,
        })
    }

    /// The index after the arguments of a template, if `!` stands at `index`.
    fn instance(&self, index: usize) -> usize {
        match self.text(index) {
            b"!" if self.text(index + 1) == b"(" => self.past(index + 1),
            b"!" if !matches!(self.text(index + 1), b"in" | b"is") => index + 2,
            _ => index,
        }
    }

    /// The index after the type at `index`, if one can stand there.
    fn type_end(&self, index: usize) -> Option<usize> {
        let mut at = index;
        while is_qualifier(self.text(at)) && self.text(at + 1) != b"(" {
            at += 1;
        }
        let word = self.text(at);
        let mut dotted = true;
        if is_basic(word) {
            (at, dotted) = (at + 1, false);
        } else if is_qualifier(word) || matches!(word, b"typeof" | b"__traits" | b"__vector" | b"mixin") {
            at = self.arguments(at + 1);
        } else {
            at += usize::from(word == b".");
            if !self.is_name(at) {
                return None;
            }
            at = self.instance(at + 1);
        }
        while dotted && self.text(at) == b"." && self.is_name(at + 1) {
            at = self.instance(at + 2);
        }
        loop {
            at = match self.text(at) {
                b"*" => at + 1,
                b"[" if self.past(at) > at => self.past(at),
                b"function" | b"delegate" if self.text(at + 1) == b"(" => {
                    let mut end = self.past(at + 1);
                    while let Some(next) = self.attribute(end).filter(|next| *next > end) {
                        end = next;
                    }
                    end
                }
                _ => return (at > index).then_some(at),
            };
        }
    }

    /// The name that what begins at `index` declares.
    fn declared(&mut self, index: usize) -> Option<(usize, Class)> {
        let top = self.top();
        let (storage, lone, statement) = (top.storage, top.lone, top.holds_statements());
        let condition = top.bracket == Bracket::Head && !top.lone;
        if let Some(name) = self.type_end(index).filter(|name| self.is_name(*name)) {
            return match self.text(name + 1) {
                b"(" if statement => Some((name, Class::TypedRoutine)),
                b"=" | b";" | b"," | b")" | b"[" | b":" | b"..." | b"in" => Some((name, Class::Typed)),
                b"" | b"}" if statement => Some((name, Class::Typed)),
                b"=>" | b"(" => None,
                _ => (!condition).then_some((name, Class::Typed)),
            };
        }
        match self.text(index + 1) {
            _ if !self.is_name(index) => None,
            b"(" if storage && statement => Some((index, Class::Routine)),
            b"=" if storage || lone => Some((index, Class::Declared)),
            b"," | b";" | b")" | b":" | b"..." if storage && statement || lone => Some((index, Class::Declared)),
            _ => None,
        }
    }

    /// The `;` that ends what stands at `index`, or the end of the block.
    fn statement_end(&self, index: usize) -> usize {
        self.ends.get(index).copied().unwrap_or(index)
    }

    /// The end of `function int` in `function int (int a) { ... }`.
    fn literal(&self, index: usize) -> usize {
        let mut at = index + 1;
        while let Some(end) = self.attribute(at) {
            at = end;
        }
        self.type_end(at).filter(|end| self.text(*end) == b"(").unwrap_or(at)
    }

    /// The words after the parameters of a function or in the header of a type.
    fn trailer(&mut self, index: usize) -> Option<(Class, usize)> {
        let signature = self.top().mode == Mode::Signature;
        if self.trailing || signature {
            if let Some(end) = self.attribute(index) {
                return Some((Class::Attribute, end - index));
            }
        }
        let after = self.text(index + 1);
        match self.text(index) {
            b"if" if signature || self.top().mode == Mode::Header => self.head = Some(Bracket::Head),
            b"in" | b"out" if signature => {
                // `out (r) { ... }` checks `r`, `out (r; r > 0)` is all there is.
                self.contract = after == b"{" || self.mates.get(index + 1) == Some(&(index + 3)) && self.text(index) == b"out";
                self.head = (after == b"(").then_some(Bracket::Head);
            }
            b"do" | b"body" if signature && after == b"{" => return Some((Class::Attribute, 1)),
            b"return" if signature => return Some((Class::Attribute, 1)),
            _ => return None,
        }
        Some((Class::Keyword, 1))
    }

    /// `alias a this`, `alias this = a`
    fn renames_this(&self, index: usize) -> bool {
        self.text(index + 1) == b"this" || self.text(self.statement_end(index).saturating_sub(1)) == b"this" && self.text(index + 2) != b"="
    }

    /// `int*`: no value follows, or the name that this declares does.
    fn is_pointer(&mut self, index: usize) -> bool {
        if self.top().name.is_some_and(|(name, _)| name > index) {
            return true;
        }
        let mut next = index + 1;
        while self.text(next) == b"*" {
            next += 1;
        }
        match self.code.get(next).map(|token| token.sort) {
            Some(Sort::Word) => matches!(self.text(next), b"function" | b"delegate" | b"in" | b"is"),
            Some(Sort::Operator) => !matches!(self.text(next), b"(" | b"&" | b"-" | b"+" | b"!" | b"~" | b"++" | b"--" | b"." | b"$"),
            sort => sort.is_none(),
        }
    }

    /// True for what follows the parameters of a function without a name.
    fn is_lambda(&self, after: usize) -> bool {
        let mut end = after;
        while let Some(next) = self.attribute(end).filter(|next| *next > end) {
            end = next;
        }
        matches!(self.text(end), b"=>" | b"{")
    }
}
