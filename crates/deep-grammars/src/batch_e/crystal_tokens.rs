//! Where each Crystal token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Crystal token is depends on what stands around it. A space hands
//! arguments to a method, `{` opens a block or a tuple, `if` starts a block or
//! ends a statement, `*` multiplies, splats or makes a pointer type, and `:`
//! is part of a symbol, a label, a ternary or a declaration. The cutter keeps
//! the open brackets, blocks and macro tags and decides each of these once, so
//! neither reader has to and both cut a file at the same places.

use super::crystal_scan::{at, heredoc, text_stop, Level, Quotes, Stop};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A line break that ends a statement.
    Newline,
    /// The space before the first argument of a call without parentheses.
    Argument,
    Name,
    /// `nil`, `true`, `$~`, and a `*` or a `->` that stands alone.
    Constant,
    Number,
    /// `@name`
    Instance,
    /// `@@name`
    Shared,
    Symbol,
    /// A string or a character with no code in it.
    Text,
    Regex,
    /// Text that never closes.
    Broken,
    /// `name:`, `"name":`
    Label,
    /// The `:` after a name that code writes: `{{name}}: 1`.
    Named,
    Keyword,
    /// A `def` or a `fun` without a body.
    Declare,
    /// The `if` of `a if b`.
    Modifier,
    /// What a macro tag does: the `if` of `{% if a %}`.
    Control,
    Open(Bracket),
    Close(Bracket),
    /// Between the items of a bracket.
    Comma,
    /// Outside any bracket.
    BareComma,
    Semicolon,
    /// `.`, and the `::` between two names.
    Dot,
    /// `.` or `&.` with nothing before it: the value at hand is meant.
    Implicit,
    /// The `::` before a name.
    Global,
    Infix(Level),
    Prefix,
    /// The `*` of `Char*`, the `?` of `String?`, the `..` of `1..`.
    Postfix,
    /// The `->` of a function that is written out: `->(x : T) { x }`.
    Proc,
    /// The `:` before a type.
    Typed,
    Question,
    /// The `:` that answers a `?`.
    Otherwise,
    /// The delimiter that opens a string with code in it.
    StringOpen,
    StringText,
    StringClose,
    /// What stands before the first `{{` of a name that code writes.
    Stem,
    /// What stands after one: the `_name` of `{{prefix}}_name`.
    Tail,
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
    /// `x[a]`
    Index,
    /// `{a, b}`, `{a: 1}`, `{a => b}`
    Tuple,
    /// `f { a }`
    Block,
    /// `-> { a }`
    Body,
    /// `|a, b|`
    Params,
    /// `@[A]`
    Annotation,
    /// `#{a}`
    Field,
    /// `{{a}}`
    Macro,
    /// `{{a}}` in the middle of a name.
    Glued,
    /// `{% a %}` where a statement or an item stands.
    Tag,
    /// `{% if a %}` where a value stands.
    Choice,
    /// The `{% end %}` of that value.
    Chosen,
    /// `{% a %}` in the middle of a value.
    Inner,
}

impl Bracket {
    fn closer(self) -> &'static [u8] {
        match self {
            Bracket::Group | Bracket::Call => b")",
            Bracket::Array | Bracket::Index | Bracket::Annotation => b"]",
            Bracket::Tuple | Bracket::Block | Bracket::Body | Bracket::Field => b"}",
            Bracket::Params => b"|",
            Bracket::Macro | Bracket::Glued => b"}}",
            Bracket::Tag | Bracket::Choice | Bracket::Chosen | Bracket::Inner => b"%}",
        }
    }

    fn is_tag(self) -> bool {
        self.closer() == b"%}"
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Scope {
    /// The file, or a block that `end` closes.
    Block,
    Bracket(Bracket),
    /// A string with code in it.
    Text(Quotes),
}

struct Frame {
    scope: Scope,
    /// The text of a macro, where `{{` is code in a string too.
    macros: bool,
    /// The declarations of a `lib`: a `fun` in it has no body.
    lib: bool,
    /// `asm(...)`: its `:` separates.
    asm: bool,
    /// How many `?` wait for their `:`.
    ternaries: u32,
    /// A `->` waits for its body.
    proc: bool,
    /// The arms after this tag are not read.
    skips: bool,
    /// What the state was before a tag or a heredoc.
    before: State,
}

/// What the last token asks of the next one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    /// `.`: a name follows, whatever it spells.
    Dot,
    /// `def`, `macro`, `fun`: so does the name of a method.
    Def,
    Abstract,
    /// `return`: a line break after it counts and an `if` belongs to it.
    Jump,
    /// `begin`, `else`: a line break after it counts.
    Header,
    /// `do`, `{`: a `|` opens the parameters.
    Block,
    /// `asm`
    Asm,
    /// `{{a}}`, or a part of a name: what touches it goes on with the name.
    Glue,
    /// A type, or a value that ends as one does: a `?` that touches it is of it.
    Type,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct State {
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// That value may be a method that takes what follows a space.
    callable: bool,
    /// A statement or an item starts here.
    start: bool,
    after: After,
}

const START: State = State { operand: false, callable: false, start: true, after: After::Nothing };

/// A macro tag that waits for its `{% end %}`.
struct Tag {
    bracket: Bracket,
    /// How many frames were open before it.
    frames: usize,
}

pub struct Cutter {
    frames: Vec<Frame>,
    /// How many blocks are open.
    blocks: usize,
    state: State,
    /// A blank stands before the next token.
    spaced: bool,
    /// The name being defined goes on: `def self.`, `def {{name}}=`.
    defines: bool,
    /// The `yield` of a `with a yield` is still to come.
    lends: bool,
    tags: Vec<Tag>,
    /// Heredocs that begin on the next line.
    waiting: std::collections::VecDeque<Quotes>,
    /// The arms of the tag that ends here repeat the block of the first one.
    skip: bool,
}

impl Default for Cutter {
    fn default() -> Self {
        let file =
            Frame { scope: Scope::Block, macros: false, lib: false, asm: false, ternaries: 0, proc: false, skips: false, before: START };
        Cutter {
            frames: vec![file],
            blocks: 0,
            state: START,
            spaced: true,
            defines: false,
            lends: false,
            tags: Vec::new(),
            waiting: Default::default(),
            skip: false,
        }
    }
}

impl Cutter {
    fn top(&mut self) -> &mut Frame {
        // The frame of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    fn within(&self, bracket: Bracket) -> bool {
        self.frames.last().is_some_and(|frame| frame.scope == Scope::Bracket(bracket))
    }

    /// True where a line break ends a statement.
    fn states(&self) -> bool {
        self.frames.last().is_some_and(|frame| {
            matches!(
                frame.scope,
                Scope::Block | Scope::Bracket(Bracket::Group | Bracket::Block | Bracket::Body | Bracket::Field)
            ) || matches!(frame.scope, Scope::Bracket(bracket) if bracket.is_tag())
        })
    }

    fn push(&mut self, scope: Scope) {
        self.blocks += usize::from(scope == Scope::Block);
        let before = self.state;
        let (macros, lib) = (self.top().macros, self.top().lib);
        self.frames.push(Frame { scope, macros, lib, asm: false, ternaries: 0, proc: false, skips: false, before });
    }

    fn open(&mut self, bracket: Bracket, end: usize) -> (Class, usize) {
        let asm = bracket == Bracket::Call && self.state.after == After::Asm;
        // The parameters of a method end its name.
        self.defines &= bracket != Bracket::Call;
        self.push(Scope::Bracket(bracket));
        self.top().asm = asm;
        (Class::Open(bracket), end)
    }

    /// `end` closes the block around it, and what never closed in that block.
    fn end(&mut self) {
        let block = self.frames.iter().rposition(|frame| match frame.scope {
            Scope::Bracket(bracket) => bracket.is_tag() || bracket == Bracket::Macro,
            _ => frame.scope == Scope::Block,
        });
        if let Some(at) = block.filter(|at| *at > 0 && self.frames[*at].scope == Scope::Block) {
            self.frames.truncate(at);
            self.blocks -= 1;
        }
    }

    /// Ends what a line or a `;` ends.
    fn settle(&mut self) {
        let top = self.top();
        (top.ternaries, top.proc) = (0, false);
        (self.defines, self.lends) = (false, false);
    }

    /// Opens a string, or takes it whole when there is no code in it.
    fn string(&mut self, src: &[u8], start: usize, mut quotes: Quotes, from: usize) -> (Class, usize) {
        let regex = at(src, start) == b'/' || src[start..].starts_with(b"%r");
        let macros = self.macros();
        let mut scan = quotes.clone();
        match text_stop(src, from, &mut scan, macros) {
            Stop::Close(_, end) if regex => (Class::Regex, flags_end(src, end)),
            Stop::Close(_, end) if at(src, end) == b':' && at(src, end + 1) != b':' && at(src, start) == b'"' => {
                (if self.top().ternaries == 0 { Class::Label } else { Class::Text }, end + usize::from(self.top().ternaries == 0))
            }
            Stop::Close(_, end) => (Class::Text, end),
            Stop::Code(_) => {
                quotes.depth = 0;
                self.push(Scope::Text(quotes));
                (Class::StringOpen, from)
            }
            Stop::End => (Class::Broken, src.len()),
        }
    }

    fn macros(&mut self) -> bool {
        self.top().macros || !self.tags.is_empty()
    }

    /// The body of a heredoc, from the line break before it on.
    fn heredoc(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        let state = self.state;
        let Some(quotes) = self.waiting.pop_front() else { return (Class::Other, start + 1, None) };
        let macros = self.macros();
        match text_stop(src, start + 1, &mut quotes.clone(), macros) {
            Stop::Close(_, end) => (Class::Text, end, Some(state)),
            Stop::Code(_) => {
                self.push(Scope::Text(quotes));
                (Class::StringOpen, start + 1, None)
            }
            Stop::End => (Class::Broken, src.len(), None),
        }
    }

    /// The inside of a string with code in it.
    fn text(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        let macros = self.macros();
        let regex = |quotes: &Quotes| quotes.open == b'/';
        let Scope::Text(quotes) = &mut self.top().scope else { return (Class::Other, start + 1, None) };
        match text_stop(src, start, quotes, macros) {
            Stop::Close(from, end) if from == start => {
                let (body, end) = (quotes.heredoc.is_some(), if regex(quotes) { flags_end(src, end) } else { end });
                let frame = self.frames.pop();
                (Class::StringClose, end, frame.filter(|_| body).map(|frame| frame.before))
            }
            Stop::Close(from, _) => (Class::StringText, from, None),
            Stop::Code(code) if code > start => (Class::StringText, code, None),
            Stop::Code(_) => {
                let bracket = if at(src, start) == b'#' { Bracket::Field } else { Bracket::Macro };
                let (class, end) = self.open(bracket, start + 2);
                (class, end, None)
            }
            Stop::End => (Class::Broken, src.len(), None),
        }
    }

    /// True where a `,` belongs to no bracket.
    fn unbracketed(&self) -> bool {
        self.frames.last().is_some_and(|frame| {
            matches!(frame.scope, Scope::Block | Scope::Bracket(Bracket::Block | Bracket::Body))
        })
    }

    fn closes(&self, src: &[u8], start: usize) -> bool {
        match self.frames.last().map(|frame| &frame.scope) {
            Some(Scope::Bracket(bracket)) => src[start..].starts_with(bracket.closer()),
            _ => false,
        }
    }

    fn close(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        let Some(Frame { scope: Scope::Bracket(bracket), before, skips, .. }) = self.frames.pop() else {
            return (Class::Other, start + 1, None);
        };
        let mut end = start + bracket.closer().len();
        if bracket == Bracket::Index && at(src, end) == b'?' && self.top().ternaries == 0 {
            end += 1;
        }
        self.skip = skips;
        (Class::Close(bracket), end, (bracket == Bracket::Inner).then_some(before))
    }
}

fn flags_end(src: &[u8], end: usize) -> usize {
    end + src[end..].iter().take_while(|byte| matches!(byte, b'i' | b'm' | b'x')).count()
}
