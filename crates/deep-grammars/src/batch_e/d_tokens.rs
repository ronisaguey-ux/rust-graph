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

use std::cell::RefCell;
use super::d_scan::{level, next, pairs_into, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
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
    pub start: u32,
    pub end: u32,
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

const SCRATCH_CAP: usize = 65_536;

struct Scratch {
    code: Vec<Raw>,
    gaps: Vec<Raw>,
    mates: Vec<u32>,
    open: Vec<u32>,
    ends: Vec<u32>,
    frames: Vec<Frame>,
    found: Vec<Token>,
}

impl Scratch {
    const fn new() -> Self {
        Self {
            code: Vec::new(),
            gaps: Vec::new(),
            mates: Vec::new(),
            open: Vec::new(),
            ends: Vec::new(),
            frames: Vec::new(),
            found: Vec::new(),
        }
    }

    fn trim(&mut self) {
        if self.code.capacity() > SCRATCH_CAP {
            self.code.clear();
            self.code.shrink_to(SCRATCH_CAP);
        }
        if self.gaps.capacity() > SCRATCH_CAP {
            self.gaps.clear();
            self.gaps.shrink_to(SCRATCH_CAP);
        }
        if self.mates.capacity() > SCRATCH_CAP {
            self.mates.clear();
            self.mates.shrink_to(SCRATCH_CAP);
        }
        if self.ends.capacity() > SCRATCH_CAP {
            self.ends.clear();
            self.ends.shrink_to(SCRATCH_CAP);
        }
        if self.found.capacity() > SCRATCH_CAP {
            self.found.clear();
            self.found.shrink_to(SCRATCH_CAP);
        }
    }
}

thread_local! {
    static SCRATCH: RefCell<Scratch> = const { RefCell::new(Scratch::new()) };
}

struct Cutter<'a, 's> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: &'s [Raw],
    /// The bracket each bracket belongs to.
    mates: &'s [u32],
    /// The first `;` from each token on outside a bracket, or the end of the
    /// bracket around it.
    ends: &'s [u32],
    frames: &'s mut Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// Parameters have been read, so attributes may follow.
    trailing: bool,
    /// What the next `(` opens, if a word has decided that.
    head: Option<Bracket>,
    /// An `in` or an `out` waits for its statements.
    contract: bool,
    found: &'s mut Vec<Token>,
}

/// Classifies the non-trivia tokens of `src` into `scratch.found` (and trivia
/// into `scratch.gaps` when `collect_gaps` is true), reusing scratch buffers.
fn classify_into(src: &[u8], collect_gaps: bool, scratch: &mut Scratch) {
    scratch.code.clear();
    scratch.gaps.clear();
    scratch.found.clear();
    let est = src.len() / 5 + 16;
    if scratch.code.capacity() < est {
        scratch.code.reserve(est - scratch.code.len());
    }
    if collect_gaps && scratch.gaps.capacity() < est {
        scratch.gaps.reserve(est - scratch.gaps.len());
    }
    let mut start = 0;
    let len = src.len();
    while start < len {
        let token = next(src, start);
        start = token.end as usize;
        if matches!(token.sort, Sort::Blank | Sort::Comment) {
            if collect_gaps {
                scratch.gaps.push(token);
            }
        } else {
            scratch.code.push(token);
        }
    }
    pairs_into(src, &scratch.code, &mut scratch.mates, &mut scratch.open);
    let n = scratch.code.len();
    scratch.ends.clear();
    scratch.ends.extend(0..=n as u32);
    for index in (0..n).rev() {
        let tok = scratch.code[index];
        let is_stop = tok.end - tok.start == 1
            && matches!(src[tok.start as usize], b';' | b'}' | b')' | b']');
        if !is_stop {
            let mate = scratch.mates[index] as usize;
            scratch.ends[index] = scratch.ends[mate.max(index) + 1];
        }
    }
    scratch.frames.clear();
    scratch.frames.push(Frame::new(Bracket::Block, usize::MAX, false));
    if scratch.found.capacity() < n {
        scratch.found.reserve(n - scratch.found.len());
    }
    let mut cutter = Cutter {
        src,
        code: &scratch.code,
        mates: &scratch.mates,
        ends: &scratch.ends,
        frames: &mut scratch.frames,
        last: Class::Semicolon,
        operand: false,
        trailing: false,
        head: None,
        contract: false,
        found: &mut scratch.found,
    };
    let mut index = 0;
    while index < cutter.code.len() {
        let (class, count) = cutter.class(index);
        let end = cutter.code[index + count - 1].end;
        cutter.found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index, index + count);
        index += count;
    }
}

/// Only the non-blank, non-comment tokens of `src`.
#[allow(dead_code)]
pub fn cut_code(src: &[u8]) -> Vec<Token> {
    SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        classify_into(src, false, &mut scratch);
        let out = scratch.found.clone();
        scratch.trim();
        out
    })
}

/// All tokens of `src`, one after the other and without gaps, written into `out`.
#[allow(dead_code)]
pub fn cut_into(src: &[u8], out: &mut Vec<Token>) {
    SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        classify_into(src, true, &mut scratch);
        out.clear();
        let total = scratch.found.len() + scratch.gaps.len();
        if out.capacity() < total {
            out.reserve(total - out.len());
        }
        let gaps = &scratch.gaps;
        let mut gi = 0;
        let glen = gaps.len();
        for &token in &scratch.found {
            while gi < glen && gaps[gi].start < token.end {
                let gap = gaps[gi];
                gi += 1;
                // A comment in `cast( /* a */ T)` is part of that token.
                if gap.start < token.start {
                    out.push(trivia(gap));
                }
            }
            out.push(token);
        }
        while gi < glen {
            out.push(trivia(gaps[gi]));
            gi += 1;
        }
        scratch.trim();
    })
}

#[allow(dead_code)]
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

impl<'a, 's> Cutter<'a, 's> {
    #[inline(always)]
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start as usize..token.end as usize])
    }

    #[inline(always)]
    fn top(&mut self) -> &mut Frame {
        // The frame of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    #[inline(always)]
    fn is_name(&self, index: usize) -> bool {
        self.code.get(index).is_some_and(|token| token.sort == Sort::Word) && !is_reserved(self.text(index))
    }

    /// The index after the bracket at `index`, or `index` if none opens there.
    #[inline(always)]
    fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |&mate| {
            let m = mate as usize;
            if m > index { m + 1 } else { index }
        })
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
    #[inline(always)]
    fn statement_end(&self, index: usize) -> usize {
        self.ends.get(index).map_or(index, |&e| e as usize)
    }

    /// What the token at `index` is, and how many it takes together.
    fn class(&mut self, index: usize) -> (Class, usize) {
        if let Some((name, class)) = self.top().name {
            if name == index {
                self.top().name = None;
                return (class, 1);
            }
        }
        match self.code[index].sort {
            Sort::Number => (Class::Constant, 1),
            Sort::Text => (Class::Text, 1),
            Sort::Broken => (Class::Broken, 1),
            Sort::Word if self.last == Class::Dot => (Class::Name, 1),
            Sort::Word => self.word(index),
            Sort::Operator => self.operator(index),
            _ => (Class::Other, 1),
        }
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let word = self.text(index);
        if self.top().start {
            if let Some(found) = self.opening(index) {
                return found;
            }
        } else if let Some(found) = self.trailer(index) {
            return found;
        }
        let bracket = self.text(index + 1) == b"(";
        let whole = self.arguments(index + 1) - index;
        let class = match word {
            b"is" | b"in" if self.operand => Class::Infix(Level::Compare),
            b"is" | b"typeof" | b"__traits" | b"__vector" if bracket => return (Class::Constant, whole),
            b"cast" if bracket => return (Class::Prefix, whole),
            b"new" => Class::New,
            b"class" if self.last == Class::New => {
                self.top().nested = true;
                self.head = bracket.then_some(Bracket::Call);
                Class::NewClass
            }
            b"throw" => Class::Keyword,
            b"function" | b"delegate" if self.operand => {
                self.head = Some(Bracket::Params);
                Class::FunctionType
            }
            b"function" | b"delegate" => return (Class::Prefix, self.literal(index) - index),
            b"delete" => Class::Prefix,
            _ if is_storage(word) => match self.text(index + 1) {
                _ if self.operand => return (Class::Postfix, self.arguments(index + 1) - index),
                b")" | b"," | b";" | b"]" => Class::Constant,
                _ => return (Class::Prefix, self.attribute(index).map_or(1, |end| end - index)),
            },
            b"this" | b"super" => Class::Name,
            _ if is_reserved(word) => Class::Constant,
            _ if self.text(index + 1) == b"=>" => Class::Parameter,
            _ => Class::Name,
        };
        (class, 1)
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
                self.contract = after == b"{" || self.mates.get(index + 1).is_some_and(|&m| m as usize == index + 3) && self.text(index) == b"out";
                self.head = (after == b"(").then_some(Bracket::Head);
            }
            b"do" | b"body" if signature && after == b"{" => return Some((Class::Attribute, 1)),
            b"return" if signature => return Some((Class::Attribute, 1)),
            _ => return None,
        }
        Some((Class::Keyword, 1))
    }

    /// The word a statement, a parameter or a condition begins with.
    fn opening(&mut self, index: usize) -> Option<(Class, usize)> {
        let (word, after) = (self.text(index), self.text(index + 1));
        if self.top().holds_statements() {
            if let Some(found) = self.statement(index) {
                return Some(found);
            }
        } else if matches!(word, b"in" | b"out" | b"lazy" | b"return") || word == b"this" && self.is_name(index + 1) {
            self.top().storage = word == b"this";
            return Some((Class::Attribute, 1));
        }
        if let Some(end) = self.attribute(index) {
            // `scope(exit) f();` and `pragma(msg) f();` do not declare.
            let runs = matches!(word, b"scope" | b"pragma") && after == b"(";
            self.top().storage |= !runs;
            return Some((Class::Attribute, end - index));
        }
        self.declaration(index);
        let first = self.top().name.take_if(|(name, _)| *name == index);
        first.map(|(_, class)| (class, 1))
    }

    /// Looks for the name that the rest of the statement declares.
    fn declaration(&mut self, index: usize) {
        let name = self.declared(index);
        let top = self.top();
        (top.start, top.name, top.declares) = (false, name, name.is_some());
    }

    fn statement(&mut self, index: usize) -> Option<(Class, usize)> {
        let (word, after) = (self.text(index), self.text(index + 1));
        let to = |end: usize| Some(end - index);
        let whole = self.arguments(index + 1);
        // What is one token to the end of the statement, or of its bracket.
        let opaque = match word {
            b"goto" | b"break" | b"continue" => to(self.statement_end(index)).map(|count| (Class::Constant, count)),
            b"asm" => {
                let mut end = index + 1;
                while let Some(next) = self.attribute(end) {
                    end = next;
                }
                to(self.past(end)).map(|count| (Class::Constant, count.max(1)))
            }
            b"alias" if self.renames_this(index) => to(self.statement_end(index)).map(|count| (Class::Attribute, count)),
            b"version" | b"debug" if after == b"=" => to(self.statement_end(index)).map(|count| (Class::Attribute, count)),
            b"version" | b"debug" => to(whole).map(|count| (Class::Condition, count)),
            b"mixin" if after == b"template" => Some((Class::Attribute, 1)),
            // A label.
            _ if after == b":" && self.is_name(index) => Some((Class::Attribute, 2)),
            _ => None,
        };
        if opaque.is_some() {
            return opaque;
        }
        let runs = self.top().runs;
        let mut mode = Mode::Plain;
        let (mut start, mut count) = (false, 1);
        match word {
            b"module" => {}
            b"import" if after != b"(" => mode = Mode::Import,
            b"public" | b"static" if after == b"import" => (mode, count) = (Mode::Import, 2),
            b"public" if after == b"static" && self.text(index + 2) == b"import" => (mode, count) = (Mode::Import, 3),
            b"static" if after == b"public" && self.text(index + 2) == b"import" => (mode, count) = (Mode::Import, 3),
            b"struct" | b"class" | b"interface" | b"union" | b"template" => mode = Mode::Header,
            b"enum" if matches!(after, b"{" | b":") => mode = Mode::Values,
            b"enum" if self.is_name(index + 1) && matches!(self.text(index + 2), b"{" | b":" | b";") => mode = Mode::Values,
            b"if" | b"while" | b"for" | b"foreach" | b"foreach_reverse" | b"switch" | b"with" | b"catch" | b"synchronized"
                if after == b"(" =>
            {
                self.head = Some(Bracket::Head);
            }
            b"else" | b"do" | b"try" | b"finally" | b"catch" => start = true,
            b"mixin" if after != b"(" => start = true,
            b"case" => mode = Mode::Case,
            b"default" if after == b":" => mode = Mode::Case,
            b"return" | b"throw" => {}
            b"unittest" | b"invariant" => return Some(self.routine(1)),
            b"this" if after == b"(" && !(runs && self.text(whole) == b";") => return Some(self.routine(1)),
            _ => return None,
        }
        let top = self.top();
        (top.start, top.mode) = (start, mode);
        if matches!(mode, Mode::Header | Mode::Values) && self.is_name(index + 1) {
            self.top().name = Some((index + 1, Class::Declared));
        }
        Some((Class::Keyword, count))
    }

    /// `alias a this`, `alias this = a`
    fn renames_this(&self, index: usize) -> bool {
        self.text(index + 1) == b"this" || self.text(self.statement_end(index).saturating_sub(1)) == b"this" && self.text(index + 2) != b"="
    }

    fn routine(&mut self, count: usize) -> (Class, usize) {
        self.top().start = false;
        (Class::Routine, count)
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let (op, after, operand) = (self.text(index), self.text(index + 1), self.operand);
        if op == b"@" {
            self.top().storage = true;
            let class = match self.top().start || self.trailing || self.top().mode == Mode::Signature {
                true => Class::Attribute,
                false if operand => Class::Postfix,
                false => Class::Prefix,
            };
            return (class, self.attribute(index).map_or(1, |end| end - index));
        }
        if self.top().start && op != b"{" {
            match op {
                b".." => return (Class::Attribute, 1),
                b"~" if after == b"this" => return self.routine(2),
                b"." => self.declaration(index),
                b":" | b";" => {}
                _ => self.top().start = false,
            }
        }
        let class = match op {
            b"(" | b"[" | b"{" => self.open(index),
            b")" | b"]" | b"}" => self.close(index),
            b"," => Class::Comma,
            b";" => Class::Semicolon,
            b":" if self.top().choices > 0 => Class::Otherwise,
            b":" if self.top().holds_statements() => Class::Colon,
            b":" => Class::Pair,
            b"?" => Class::Choice,
            b"=>" => Class::Arrow,
            b"." if operand => Class::Dot,
            b"$" => Class::Constant,
            b"..." if !operand => Class::Constant,
            b"++" | b"--" | b"..." if operand => Class::Postfix,
            b"!" if operand && matches!(after, b"in" | b"is") => return (Class::Infix(Level::Compare), 2),
            b"!" if operand => Class::Bang,
            b"*" if operand && self.is_pointer(index) => Class::Postfix,
            b"." | b"!" | b"*" | b"&" | b"+" | b"-" | b"~" | b"++" | b"--" if !operand => Class::Prefix,
            _ => match level(op) {
                Some(level) => Class::Infix(level),
                None if op.ends_with(b"=") => Class::Assign,
                None => Class::Other,
            },
        };
        (class, 1)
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

    fn open(&mut self, index: usize) -> Class {
        let (after, operand, last) = (self.past(index), self.operand, self.last);
        let word = self.text(index.wrapping_sub(1));
        let head = self.head.take();
        let contract = self.text(index) == b"{" && std::mem::take(&mut self.contract);
        let top = self.top();
        let (mode, runs, nested, begins) = (top.mode, top.runs, top.nested, top.start && top.holds_statements());
        let bracket = match self.text(index) {
            b"[" if operand => Bracket::Index,
            b"[" => Bracket::Array,
            b"(" if last == Class::Bang => Bracket::Template,
            b"(" => match head {
                Some(head) => head,
                None if matches!(mode, Mode::Signature | Mode::Header) => Bracket::Params,
                None if operand => Bracket::Call,
                None if self.is_lambda(after) => Bracket::Lambda,
                None => Bracket::Group,
            },
            _ if contract => Bracket::Contract,
            _ if matches!(mode, Mode::Signature | Mode::Header) || nested => Bracket::Block,
            _ if mode == Mode::Values => Bracket::Members,
            _ if begins => Bracket::Block,
            _ if self.trailing || matches!(word, b"function" | b"delegate") || self.is_code(index) => Bracket::Body,
            _ => Bracket::Fields,
        };
        let runs = match bracket {
            Bracket::Block if mode == Mode::Plain && !nested => runs,
            Bracket::Block => mode == Mode::Signature,
            _ => true,
        };
        let mut frame = Frame::new(bracket, index, runs);
        frame.lone |= match bracket {
            // The parameters of a template stand before those of a function.
            Bracket::Params => mode == Mode::Header || mode == Mode::Signature && matches!(self.text(after), b"(" | b"="),
            Bracket::Head => matches!(word, b"foreach" | b"foreach_reverse" | b"out"),
            _ => false,
        };
        self.frames.push(frame);
        Class::Open(bracket)
    }

    /// True for what follows the parameters of a function without a name.
    fn is_lambda(&self, after: usize) -> bool {
        let mut end = after;
        while let Some(next) = self.attribute(end).filter(|next| *next > end) {
            end = next;
        }
        matches!(self.text(end), b"=>" | b"{")
    }

    /// True for a brace that holds statements and not the values of fields.
    fn is_code(&mut self, index: usize) -> bool {
        let (at, around) = (index + 1, self.top().bracket);
        if self.text(at) == b"}" {
            return matches!(around, Bracket::Call | Bracket::Template);
        }
        if around == Bracket::Template || is_statement(self.text(at)) || self.attribute(at).is_some() {
            return true;
        }
        self.text(self.statement_end(at)) == b";"
    }

    fn close(&mut self, index: usize) -> Class {
        let open = self.mates[index] as usize;
        match self.frames.iter().rposition(|frame| frame.open == open && open != index) {
            Some(at) => {
                let bracket = self.frames[at].bracket;
                self.frames.truncate(at);
                Class::Close(bracket)
            }
            None => Class::Other,
        }
    }

    /// Remembers what the token at `index` means for the one at `next`.
    fn follow(&mut self, class: Class, index: usize, next: usize) {
        let operand = self.operand;
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Postfix => true,
            Class::Declared | Class::Typed | Class::Routine | Class::TypedRoutine => true,
            Class::Close(bracket) => {
                !matches!(bracket, Bracket::Head | Bracket::Block | Bracket::Contract | Bracket::Members | Bracket::Lambda)
            }
            Class::Attribute => operand,
            _ => false,
        };
        self.trailing = matches!(class, Class::Close(Bracket::Params | Bracket::Lambda)) || self.trailing && class == Class::Attribute;
        self.last = class;
        let another = self.is_name(next) && matches!(self.text(next + 1), b"=" | b"," | b";");
        let jumped = class == Class::Constant && self.text(index) == b"asm";
        let top = self.frames.last_mut().expect("the file has a frame");
        match class {
            Class::Routine | Class::TypedRoutine => top.mode = Mode::Signature,
            Class::Assign | Class::Arrow if top.mode == Mode::Signature => top.mode = Mode::Plain,
            Class::Choice => top.choices += 1,
            Class::Otherwise => top.choices -= 1,
            Class::Constant if jumped => {
                top.begin();
                self.operand = false;
            }
            Class::Close(Bracket::Block) if top.nested => (top.nested, self.operand) = (false, true),
            Class::Close(Bracket::Block | Bracket::Members) => top.begin(),
            Class::Close(Bracket::Head) if top.mode == Mode::Plain => (top.start, top.storage) = (true, false),
            Class::Semicolon if top.holds_statements() => top.begin(),
            Class::Semicolon => (top.start, top.lone, top.declares, top.choices) = (false, false, false, 0),
            Class::Colon if !matches!(top.mode, Mode::Header | Mode::Values | Mode::Import) => top.begin(),
            Class::Comma => {
                top.choices = 0;
                if matches!(top.bracket, Bracket::Params | Bracket::Lambda | Bracket::Members) || top.bracket == Bracket::Head && top.lone {
                    (top.start, top.storage, top.name) = (true, false, None);
                } else if top.declares && another {
                    top.name = Some((next, Class::Declared));
                }
            }
            _ => {}
        }
    }
}
