//! Where each Nim token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Nim token is depends on what stands around it. A line break ends a
//! statement, opens or closes a block or means nothing; a space hands arguments
//! to a call; `:` declares a type, names an argument or opens a body, and so
//! does `=`; `*` multiplies or exports. The cutter keeps the open brackets and
//! blocks with the words that still wait for their `:` and decides each of
//! these once, so neither reader has to and both cut a file at the same places.
//!
//! Where a block opens or closes and where a statement ends stand tokens with
//! no bytes, right after the last token of the line. [`Cutter::owes`] says how
//! many of them come next. Unlike Python's they also stand in a bracket, where
//! Nim lets a procedure or a value have a body of many lines.

use super::nim_scan::{at, Level};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// Ends a statement. It has no bytes, or it is a `;`.
    Newline,
    /// The space before the arguments of a call that is a statement: commas go
    /// on with them.
    Argument,
    /// The space before the one argument of a call in an expression.
    Single,
    Name,
    /// A number, a character, `nil`, and a type word with no type after it.
    Constant,
    Text,
    /// The string of `re"a+"`.
    Raw,
    /// Text that never closes.
    Broken,
    Keyword,
    /// The `of` of `object of Base`.
    Inherit,
    Open(Bracket),
    Close(Bracket),
    /// Between the items of a bracket.
    Comma,
    /// Between the names of a declaration, a loop or an `of`.
    ListComma,
    /// Between the arguments of a call without parentheses.
    ArgumentComma,
    /// Between the statements or the parameters in a bracket.
    Semicolon,
    /// Between statements that share a line with what they are the body of.
    Also,
    /// The `:` that opens the body of a statement: `if a:`.
    Then,
    /// The `:` that hands a body to a call: `withLock a:`.
    Do,
    /// The `=` before the body of a procedure.
    Body,
    /// The `:` before a type or a value.
    Colon,
    Assign,
    /// The `*` of `proc run*`.
    Export,
    Dot,
    Infix(Level),
    Prefix,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// `(a)`
    Group,
    /// `f(a)`
    Call,
    /// `[a]`
    Array,
    /// `x[a]`, `x[:a]`
    Index,
    /// `{a, b}`, `{a: 1}`
    Table,
    /// `x{a}`
    Lookup,
    /// `proc (a: int)`
    Params,
    /// `{.a.}`
    Pragma,
    /// The lines of a body.
    Block,
}

impl Bracket {
    fn closer(self) -> u8 {
        match self {
            Bracket::Group | Bracket::Call | Bracket::Params => b')',
            Bracket::Array | Bracket::Index => b']',
            Bracket::Table | Bracket::Lookup | Bracket::Pragma => b'}',
            Bracket::Block => 0,
        }
    }
}

/// What the lines of a block are.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Code,
    /// `let`, `var`, `const`, `using`
    Values,
    Types,
    /// The fields of an object or a tuple, the values of an `enum`.
    Fields,
}

/// A word that has not met its `:` or `=`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    /// `if`, `while`, `of`, `else` and the others that open a body.
    Clause,
    /// `for`, until its `in`.
    For,
    Case,
    /// `proc`, `iterator` and their like. `typed` where only a type can stand;
    /// `returns` once the type of the result has begun.
    Routine { typed: bool, returns: bool },
}

struct Frame {
    bracket: Bracket,
    /// Where the lines of the block stand, or of the block around a bracket.
    column: u32,
    /// What the lines are, and what this statement is.
    lines: Mode,
    mode: Mode,
    /// An item of this bracket starts with the names it declares.
    names: bool,
    /// The names being declared are still being read.
    naming: bool,
    /// A type is being read.
    typing: bool,
    /// A statement starts here.
    start: bool,
    /// Nothing but what is called has been read: `a.b(c)`.
    head: bool,
    /// The arguments of a call without parentheses are being read.
    commanded: bool,
    /// The statement has a word that an `else` or its like can go on with.
    branches: bool,
    /// The statement stands on the line of what it is the body of.
    inline: bool,
    /// The lines after this one declare what this one has begun.
    section: Option<Mode>,
    heading: Option<Mode>,
    waiting: Vec<Wait>,
}

impl Frame {
    fn new(bracket: Bracket, column: u32, lines: Mode) -> Frame {
        let mut frame = Frame {
            bracket,
            column,
            lines,
            mode: lines,
            names: false,
            naming: false,
            typing: false,
            start: true,
            head: false,
            commanded: false,
            branches: false,
            inline: false,
            section: None,
            heading: None,
            waiting: Vec::new(),
        };
        if bracket == Bracket::Block {
            frame.begin();
        }
        frame
    }

    /// A line of a block begins.
    fn begin(&mut self) {
        self.mode = self.lines;
        self.naming = self.mode != Mode::Code;
        (self.start, self.head) = (true, true);
        (self.typing, self.commanded, self.branches, self.inline) = (false, false, false, false);
        (self.section, self.heading) = (None, None);
        self.waiting.clear();
    }
}

pub struct Cutter {
    frames: Vec<Frame>,
    /// How many blocks close before the next token.
    closes: usize,
    /// What stands after them.
    then: Option<Class>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// That value may be a procedure that takes what follows a space.
    callable: bool,
    /// A blank stands before the next token.
    spaced: bool,
    /// The next token is the first of its line.
    fresh: bool,
}

impl Default for Cutter {
    fn default() -> Self {
        Cutter {
            frames: vec![Frame::new(Bracket::Block, 0, Mode::Code)],
            closes: 0,
            then: None,
            last: Class::Newline,
            operand: false,
            callable: false,
            spaced: true,
            fresh: true,
        }
    }
}

impl Cutter {
    /// How many tokens with no bytes come next.
    pub fn owes(&self) -> usize {
        self.closes + usize::from(self.then.is_some())
    }

    fn top(&mut self) -> &mut Frame {
        // The block of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    /// The nearest open bracket that is no block.
    fn bracket(&self) -> Option<usize> {
        self.frames.iter().rposition(|frame| frame.bracket != Bracket::Block)
    }

    /// The open bracket that the closer at `at` belongs to.
    fn closed(&self, src: &[u8], start: usize) -> Option<usize> {
        let pragma = src[start.min(src.len())..].starts_with(b".}");
        let byte = if pragma { b'}' } else { at(src, start) };
        if !matches!(byte, b')' | b']' | b'}') {
            return None;
        }
        self.frames.iter().rposition(|frame| {
            frame.bracket.closer() == byte && (!pragma || frame.bracket == Bracket::Pragma)
        })
    }

    /// What a `:` does is up to the last word that waits for one.
    fn colon(&mut self) -> Class {
        let top = self.top();
        while let Some(wait) = top.waiting.pop() {
            match wait {
                Wait::Routine { returns: true, .. } => {}
                Wait::Routine { typed, .. } => {
                    top.waiting.push(Wait::Routine { typed, returns: true });
                    return Class::Colon;
                }
                Wait::Case if top.mode == Mode::Fields => {
                    top.waiting.push(wait);
                    return Class::Colon;
                }
                _ => return Class::Then,
            }
        }
        if top.bracket != Bracket::Block || top.naming { Class::Colon } else { Class::Do }
    }

    fn equals(&mut self) -> Class {
        let top = self.top();
        while let Some(Wait::Routine { typed, .. }) = top.waiting.last().copied() {
            top.waiting.pop();
            if !typed {
                return Class::Body;
            }
        }
        Class::Assign
    }

    fn comma(&mut self) -> Class {
        let top = self.top();
        let lists = top.bracket == Bracket::Block
            || top.section.is_some()
            || matches!(top.waiting.last(), Some(Wait::Clause | Wait::For | Wait::Case));
        match top.commanded {
            true => Class::ArgumentComma,
            false if lists => Class::ListComma,
            false => Class::Comma,
        }
    }

    /// Closes the blocks that stand in the bracket `open`.
    fn leave(&mut self, open: usize) {
        self.closes = self.frames[open + 1..].iter().filter(|frame| frame.bracket == Bracket::Block).count();
        if self.closes > 0 {
            self.frames.truncate(open + 1);
            (self.operand, self.callable) = (true, false);
        }
    }
}

