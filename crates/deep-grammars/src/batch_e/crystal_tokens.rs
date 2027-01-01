//! Where each Crystal token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Crystal token is depends on what stands around it. A space hands
//! arguments to a method, `{` opens a block or a tuple, `if` starts a block or
//! ends a statement, `*` multiplies, splats or makes a pointer type, and `:`
//! is part of a symbol, a label, a ternary or a declaration. The cutter keeps
//! the open brackets, blocks and macro tags and decides each of these once, so
//! neither reader has to and both cut a file at the same places.

use super::crystal_scan::{
    arm_opens_block, at, blanks_end, character_end, control, heredoc, infix, is_blank, line_end, mark_end, next_code, next_word,
    number_end, operator_name, part_end, percent, starts_word, tag_end, text_stop, word_end, Level, Quotes, Stop,
};

/// What a token is. Ruby is cut into the same classes by `ruby_tokens`.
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
    /// Only in Ruby: `name:` with no value after it.
    Omitted,
    /// Only in Ruby: the word `not`.
    Not,
    /// Only in Ruby: the `do` of `while a do`.
    LoopDo,
    /// Only in Ruby: the line break before a heredoc with code in it, where a
    /// value or a statement is complete.
    HeredocOpen,
    /// Only in Ruby: the same where a value is still to come.
    LeadOpen,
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
    pub fn closer(self) -> &'static [u8] {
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
    /// Reset state for a new source file while keeping internal buffers warm.
    pub fn reset(&mut self) {
        self.frames.clear();
        self.frames.push(Frame {
            scope: Scope::Block,
            macros: false,
            lib: false,
            asm: false,
            ternaries: 0,
            proc: false,
            skips: false,
            before: START,
        });
        self.blocks = 0;
        self.state = START;
        self.spaced = true;
        self.defines = false;
        self.lends = false;
        self.tags.clear();
        self.waiting.clear();
        self.skip = false;
    }

    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if std::mem::take(&mut self.skip) {
            let end = tag_end(src, start);
            if end > start {
                return (Class::Comment, end);
            }
        }
        let before = self.state;
        let (class, end, state) = self.cut(src, start);
        self.state = match (state, class) {
            (Some(state), _) => state,
            (None, Class::Blank | Class::Comment) => before,
            (None, _) => self.follow(class, &src[start..end]),
        };
        self.spaced = matches!(class, Class::Blank | Class::Comment | Class::Newline | Class::Argument);
        (class, end)
    }

    /// The state after a token.
    fn follow(&mut self, class: Class, word: &[u8]) -> State {
        let value = |callable: bool, after: After| State { operand: true, callable, start: false, after };
        let begins = |start: bool, after: After| State { operand: false, callable: false, start, after };
        match class {
            Class::Name if self.state.after == After::Def => value(false, After::Nothing),
            Class::Name => {
                let constant = word[0].is_ascii_uppercase();
                let after = match word {
                    b"asm" => After::Asm,
                    _ if constant => After::Type,
                    _ => After::Nothing,
                };
                value(!constant && word != b"self", after)
            }
            Class::Tail => value(true, After::Glue),
            Class::Stem => begins(false, After::Glue),
            Class::Close(Bracket::Macro | Bracket::Glued) => value(true, After::Glue),
            Class::Close(Bracket::Params | Bracket::Annotation | Bracket::Tag | Bracket::Choice) => START,
            Class::Close(_) | Class::Postfix => value(false, After::Type),
            Class::Constant | Class::Number | Class::Instance | Class::Shared | Class::Symbol => value(false, After::Nothing),
            Class::Text | Class::Regex | Class::Broken | Class::StringClose => value(false, After::Nothing),
            Class::Newline | Class::Semicolon | Class::Comma | Class::BareComma => START,
            Class::Open(Bracket::Block) => begins(true, After::Block),
            Class::Open(_) => START,
            Class::Dot | Class::Implicit | Class::Global if self.defines => begins(false, After::Def),
            Class::Dot | Class::Implicit | Class::Global => begins(false, After::Dot),
            Class::Declare => begins(false, After::Def),
            Class::Keyword => match word {
                b"end" => value(false, After::Type),
                b"def" | b"macro" | b"fun" => begins(false, After::Def),
                b"abstract" => begins(true, After::Abstract),
                b"private" | b"protected" => START,
                b"return" | b"break" | b"next" => begins(false, After::Jump),
                b"do" => begins(true, After::Block),
                b"begin" | b"else" | b"ensure" | b"rescue" | b"then" | b"case" | b"select" => begins(true, After::Header),
                _ => begins(false, After::Nothing),
            },
            Class::Control => begins(true, After::Nothing),
            _ => begins(false, After::Nothing),
        }
    }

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

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        if matches!(self.top().scope, Scope::Text(_)) {
            return self.text(src, start);
        }
        let byte = at(src, start);
        if self.state.after == After::Glue && !self.spaced {
            if src[start..].starts_with(b"{{") {
                let (class, end) = self.open(Bracket::Glued, start + 2);
                return (class, end, None);
            }
            let mut end = part_end(src, start);
            if self.defines && at(src, end) == b'=' && at(src, end + 1) == b'(' {
                return (Class::Tail, end + 1, None);
            }
            let marked = mark_end(src, end) > end && (src[end] == b'!' || self.defines || !is_blank(at(src, end + 1)));
            if end > start || self.state.operand && marked {
                end = mark_end(src, end);
                end += usize::from(self.defines && at(src, end) == b'=' && at(src, end + 1) == b'(');
                return (Class::Tail, end, None);
            }
        }
        let (class, end) = match byte {
            b'\n' if !self.waiting.is_empty() => return self.heredoc(src, start),
            b'\n' => self.newline(src, start),
            b'\\' if at(src, start + 1) == b'{' && matches!(at(src, start + 2), b'{' | b'%') => {
                return self.macro_open(src, start + 1);
            }
            _ if blanks_end(src, start) > start => {
                let end = blanks_end(src, start);
                (if self.takes(src, end) { Class::Argument } else { Class::Blank }, end)
            }
            b'#' => (Class::Comment, line_end(src, start)),
            0xef if start == 0 && src.starts_with(b"\xef\xbb\xbf") => (Class::Blank, 3),
            b'{' if matches!(at(src, start + 1), b'{' | b'%') => return self.macro_open(src, start),
            b')' | b']' | b'}' | b'%' | b'|' if self.closes(src, start) => return self.close(src, start),
            _ => match self.state.after {
                After::Def => self.defined(src, start),
                After::Dot => self.field(src, start),
                _ => self.token(src, start),
            },
        };
        (class, end, None)
    }

    fn token(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let operand = self.state.operand;
        let touches = operand && !self.spaced;
        let one = start + 1;
        match at(src, start) {
            b'"' => self.string(src, start, Quotes::same(b'"'), one),
            b'`' => self.string(src, start, Quotes::same(b'`'), one),
            b'\'' => character_end(src, start).map_or((Class::Broken, one), |end| (Class::Text, end)),
            b'0'..=b'9' => (Class::Number, number_end(src, start)),
            b'(' => self.open(if touches { Bracket::Call } else { Bracket::Group }, one),
            b'[' => self.open(if operand { Bracket::Index } else { Bracket::Array }, one),
            b'{' if std::mem::take(&mut self.top().proc) => self.open(Bracket::Body, one),
            // `Set{1, 2}`
            b'{' if touches && self.state.after == After::Type && part_end(src, start - 1) == start => {
                self.open(Bracket::Tuple, one)
            }
            b'{' => self.open(if operand { Bracket::Block } else { Bracket::Tuple }, one),
            b',' => {
                self.top().ternaries = 0;
                (if self.unbracketed() { Class::BareComma } else { Class::Comma }, one)
            }
            b';' => {
                self.settle();
                (Class::Semicolon, one)
            }
            b'@' if at(src, one) == b'[' => self.open(Bracket::Annotation, start + 2),
            b'@' => {
                let class = if at(src, one) == b'@' { Class::Shared } else { Class::Instance };
                let end = part_end(src, one + usize::from(class == Class::Shared));
                (if src[end..].starts_with(b"{{") { Class::Stem } else { class }, end)
            }
            b'$' if matches!(at(src, one), b'~' | b'?') => (Class::Constant, start + 2),
            b'$' if at(src, one).is_ascii_digit() => (Class::Constant, mark_end(src, part_end(src, one))),
            b'$' if starts_word(src, one) => (Class::Name, part_end(src, one)),
            _ if starts_word(src, start) => self.word(src, start),
            _ => self.operator(src, start),
        }
    }

    /// Ends what a line or a `;` ends.
    fn settle(&mut self) {
        let top = self.top();
        (top.ternaries, top.proc) = (0, false);
        (self.defines, self.lends) = (false, false);
    }

    /// A line break ends a statement when what stands before it is complete
    /// and the next line does not go on with a `.`.
    fn newline(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = start + 1;
        let waits = matches!(self.state.after, After::Header | After::Jump | After::Block);
        if !self.states() || !(self.state.operand || waits) {
            return (Class::Blank, end);
        }
        let next = next_code(src, end);
        let goes_on = match at(src, next) {
            b'.' => at(src, next + 1) != b'.',
            b':' => self.top().ternaries > 0,
            _ => false,
        };
        if self.state.operand && goes_on {
            return (Class::Blank, next);
        }
        self.settle();
        (Class::Newline, end)
    }

    /// True when the blank that ends at `next` hands what follows to the
    /// method before it.
    fn takes(&mut self, src: &[u8], next: usize) -> bool {
        if !self.state.operand || !self.state.callable || self.within(Bracket::Params) {
            return false;
        }
        let after = at(src, next + 1);
        let tight = !is_blank(after) && after != b'\n';
        match at(src, next) {
            b'"' | b'`' | b'\'' | b'(' | b'[' | b'0'..=b'9' | b'@' | b'$' => true,
            b'{' => after == b'{' || self.yields(src, next),
            b'\\' => after == b'{' && at(src, next + 2) == b'{',
            b'-' if after == b'>' => true,
            b'-' | b'+' | b'~' => tight && after != b'=',
            b'!' => tight && !matches!(after, b'=' | b'~'),
            b'*' => tight && !matches!(after, b'=' | b')' | b',') && !is_blank(at(src, next + 2)),
            b'&' if after == b'-' => at(src, next + 2) == b'>',
            b'&' => tight && !matches!(after, b'=' | b'&' | b'+' | b'*'),
            b'/' => tight && !matches!(after, b'=' | b'/'),
            b'%' => percent(src, next).is_some() || self.macros() && starts_word(src, next + 1),
            b'<' => heredoc(src, next).is_some(),
            b':' if after == b':' => starts_word(src, next + 2),
            b':' => tight && self.top().ternaries == 0,
            _ if starts_word(src, next) => {
                let end = word_end(src, next);
                if at(src, end) == b':' && at(src, end + 1) != b':' {
                    return self.top().ternaries == 0;
                }
                let word = &src[next..end];
                !(self.lends && word == b"yield")
                    && !matches!(
                        word,
                        b"if" | b"unless" | b"while" | b"until" | b"rescue" | b"ensure" | b"do" | b"then" | b"in" | b"of" | b"end"
                            | b"else" | b"elsif" | b"when" | b"forall"
                    )
                    && !(self.state.after == After::Glue && self.opens(word))
            }
            _ => false,
        }
    }

    /// True after `yield`, where a `{` opens a tuple.
    fn yields(&self, src: &[u8], next: usize) -> bool {
        src[..next].trim_ascii_end().ends_with(b"yield")
    }

    fn opens(&self, word: &[u8]) -> bool {
        matches!(word, b"def" | b"class" | b"struct" | b"module" | b"macro" | b"enum" | b"lib" | b"annotation" | b"abstract")
    }

    /// The name of a method, after `def` or after the `.` of `def self.`.
    fn defined(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        self.defines = true;
        if let Some(end) = operator_name(src, start) {
            return (Class::Name, end);
        }
        if !starts_word(src, start) {
            return self.token(src, start);
        }
        let end = mark_end(src, part_end(src, start));
        if src[end..].starts_with(b"{{") {
            return (Class::Stem, end);
        }
        let assigns = at(src, end) == b'=' && at(src, end + 1) == b'(';
        (Class::Name, end + usize::from(assigns))
    }

    fn field(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if starts_word(src, start) {
            let end = word_end(src, start);
            return (if src[end..].starts_with(b"{{") { Class::Stem } else { Class::Name }, end);
        }
        match (at(src, start), operator_name(src, start)) {
            (b'[', None) => self.open(Bracket::Index, start + 1),
            (b'[', Some(_)) if at(src, start + 1) != b']' => self.open(Bracket::Index, start + 1),
            (_, Some(end)) => (Class::Name, end),
            _ => self.token(src, start),
        }
    }

    fn word(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = word_end(src, start);
        if self.within_tag_start(src, start) {
            if let Some((_, end)) = control(src, start) {
                return (Class::Control, end);
            }
        }
        if at(src, end) == b':' && at(src, end + 1) != b':' && self.top().ternaries == 0 {
            return (Class::Label, end + 1);
        }
        if src[end..].starts_with(b"{{") {
            return (Class::Stem, end);
        }
        (self.reserved(src, &src[start..end], end), end)
    }

    /// True for the first word of a macro tag.
    fn within_tag_start(&self, src: &[u8], start: usize) -> bool {
        self.state.start
            && self.frames.last().is_some_and(|frame| matches!(frame.scope, Scope::Bracket(bracket) if bracket.is_tag()))
            && src[..start].trim_ascii_end().ends_with(b"{%")
    }

    fn block(&mut self) -> Class {
        self.push(Scope::Block);
        Class::Keyword
    }

    /// What a word is where it stands.
    fn reserved(&mut self, src: &[u8], word: &[u8], end: usize) -> Class {
        let State { operand, start, after, .. } = self.state;
        let begins = start && self.states();
        let names = start && {
            let next = at(src, blanks_end(src, end));
            next.is_ascii_uppercase() || next == b'{'
        };
        // `getter def : Def`, and `module` as what a caller names a parameter:
        // `def run(module mod : Module)`.
        let renamed = || self.within(Bracket::Call) && declares(src, word_end(src, blanks_end(src, end)));
        let called = word != b"end" && at(src, end) == b'.' && starts_word(src, end + 1);
        if self.within(Bracket::Params) || called {
            return Class::Name;
        }
        if word != b"rescue" && self.frames.last().is_some_and(|top| top.ternaries == 0) && (declares(src, end) || renamed()) {
            return Class::Name;
        }
        match word {
            b"nil" | b"true" | b"false" => Class::Constant,
            b"if" | b"unless" | b"while" | b"until" | b"rescue" | b"ensure" if operand || after == After::Jump => Class::Modifier,
            b"if" | b"unless" | b"while" | b"until" | b"case" | b"begin" | b"class" | b"struct" | b"module" => self.block(),
            b"def" if after == After::Abstract => Class::Declare,
            b"def" => self.block(),
            b"macro" if start => {
                self.push(Scope::Block);
                self.top().macros = true;
                Class::Keyword
            }
            b"fun" if begins && self.top().lib => Class::Declare,
            b"fun" if begins => self.block(),
            b"enum" | b"annotation" if names => self.block(),
            b"lib" if names => {
                self.push(Scope::Block);
                self.top().lib = true;
                Class::Keyword
            }
            b"union" if begins && self.top().lib => self.block(),
            b"type" if begins && self.top().lib => Class::Keyword,
            b"alias" if names => Class::Keyword,
            b"select" if begins && at(src, blanks_end(src, end)) == b'\n' => self.block(),
            b"do" => {
                self.settle();
                self.block()
            }
            b"end" => {
                self.end();
                Class::Keyword
            }
            b"else" | b"elsif" | b"when" | b"then" | b"rescue" | b"ensure" => {
                self.settle();
                Class::Keyword
            }
            b"in" if begins || self.frames.last().is_some_and(|top| matches!(top.scope, Scope::Bracket(of) if of.is_tag())) => {
                Class::Keyword
            }
            b"of" | b"forall" if operand => Class::Keyword,
            b"with" if !operand && !matches!(at(src, end), b'.' | b'(') => {
                self.lends = true;
                Class::Keyword
            }
            b"yield" if operand => {
                self.lends = false;
                Class::Keyword
            }
            b"out" if !operand && (starts_word(src, blanks_end(src, end)) || at(src, blanks_end(src, end)) == b'@') => {
                Class::Prefix
            }
            b"return" | b"break" | b"next" | b"require" | b"private" | b"protected" | b"abstract" => Class::Keyword,
            _ => Class::Name,
        }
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

    /// `{{` or `{%`, whose `{` stands at `brace`.
    fn macro_open(&mut self, src: &[u8], brace: usize) -> (Class, usize, Option<State>) {
        let end = brace + 2;
        if at(src, brace + 1) == b'{' {
            self.defines |= self.state.after == After::Def;
            let (class, end) = self.open(Bracket::Macro, end);
            return (class, end, None);
        }
        let State { operand, start: begins, .. } = self.state;
        let word = control(src, end).map_or(&b""[..], |(word, _)| word);
        // Two arms that open the same block have one `end` between them.
        let mut skips = false;
        let value = !operand && !begins;
        let bracket = match word {
            b"if" | b"unless" | b"for" | b"begin" => {
                let (bracket, tag) = if value {
                    if arm_opens_block(src, end) {
                        (Bracket::Inner, Bracket::Tag)
                    } else {
                        (Bracket::Choice, Bracket::Choice)
                    }
                } else if operand && (self.unbracketed() || goes_on(src, end)) {
                    (Bracket::Inner, Bracket::Inner)
                } else {
                    (Bracket::Tag, Bracket::Tag)
                };
                self.tags.push(Tag { bracket: tag, frames: self.frames.len() });
                bracket
            }
            b"else" | b"elsif" => match self.tags.last() {
                Some(tag) if tag.bracket == Bracket::Inner => Bracket::Inner,
                Some(tag) => {
                    skips = tag.frames != self.frames.len();
                    Bracket::Tag
                }
                None => Bracket::Tag,
            },
            b"end" => match self.tags.pop().map(|tag| tag.bracket) {
                Some(Bracket::Choice) => Bracket::Chosen,
                Some(bracket) => bracket,
                None => Bracket::Tag,
            },
            _ if operand || value => Bracket::Inner,
            _ => Bracket::Tag,
        };
        let (class, end) = self.open(bracket, end);
        self.top().skips = skips;
        (class, end, None)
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

    fn operator(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let State { operand, after, .. } = self.state;
        let touches = operand && !self.spaced;
        let rest = &src[start..];
        let next = at(src, start + 1);
        match rest[0] {
            b'|' if after == After::Block => return self.open(Bracket::Params, start + 1),
            b':' => return self.colon(src, start),
            b'-' if next == b'>' => return self.arrow(src, start),
            b'.' => return self.dot(src, start),
            b'?' if operand => {
                if touches && after == After::Type || touches && after == After::Glue {
                    return (Class::Postfix, start + 1);
                }
                self.top().ternaries += 1;
                return (Class::Question, start + 1);
            }
            b'*' if operand => {
                let stars = rest.iter().take_while(|byte| **byte == b'*').count();
                if at(src, start + stars) != b'=' && (after == After::Type || touches) && stops(src, start + stars) {
                    return (Class::Postfix, start + stars);
                }
            }
            b'<' if !operand => {
                if let Some((quotes, end)) = heredoc(src, start) {
                    self.waiting.push_back(quotes);
                    return (Class::Text, end);
                }
            }
            b'/' if !operand => return self.string(src, start, Quotes::same(b'/'), start + 1),
            b'%' if !operand => {
                if let Some((quotes, end)) = percent(src, start) {
                    return self.string(src, start, quotes, end);
                }
                if starts_word(src, start + 1) {
                    return (Class::Name, part_end(src, start + 1));
                }
            }
            b'&' if !operand && next == b'.' => return (Class::Implicit, start + 2),
            b'&' | b'*' if !operand => {
                let end = start + if rest.starts_with(b"**") { 2 } else { 1 };
                let alone = matches!(at(src, end), b')' | b',' | b' ' | b'\n' | 0) || cut_off(src, end);
                return (if alone { Class::Constant } else { Class::Prefix }, end);
            }
            b'-' | b'+' | b'!' | b'~' if !operand => return (Class::Prefix, start + 1),
            _ => {}
        }
        match infix(src, start) {
            Some((_, end)) if cut_off(src, end) => (if operand { Class::Postfix } else { Class::Constant }, end),
            Some((level, end)) => (Class::Infix(level), end),
            None => (Class::Other, start + 1),
        }
    }

    fn colon(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let operand = self.state.operand;
        let touches = operand && !self.spaced;
        let path = at(src, start + 1) == b':';
        let next = start + if path { 2 } else { 1 };
        if self.top().asm {
            return (Class::Comma, next);
        }
        match (path, operand) {
            (true, true) if touches => return (Class::Dot, next),
            (true, _) => return (Class::Global, next),
            (false, true) if self.top().ternaries > 0 => {
                self.top().ternaries -= 1;
                return (Class::Otherwise, next);
            }
            (false, true) if touches => return (Class::Named, next),
            (false, true) => return (Class::Typed, next),
            (false, false) => {}
        }
        if starts_word(src, next) {
            let end = mark_end(src, part_end(src, next));
            if src[end..].starts_with(b"{{") {
                return (Class::Stem, end);
            }
            return (Class::Symbol, end + usize::from(at(src, end) == b'=' && !matches!(at(src, end + 1), b'>' | b'=' | b'~')));
        }
        if at(src, next) == b'"' {
            return match self.string(src, next, Quotes::same(b'"'), next + 1) {
                (Class::Text | Class::Label, end) => (Class::Symbol, end),
                other => other,
            };
        }
        if src[next..].starts_with(b"{{") {
            return (Class::Stem, next);
        }
        operator_name(src, next).map_or((Class::Typed, next), |end| (Class::Symbol, end))
    }

    fn arrow(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = start + 2;
        if self.state.operand {
            return (if stops(src, end) { Class::Postfix } else { Class::Infix(Level::Arrow) }, end);
        }
        let next = blanks_end(src, end);
        let literal = match at(src, next) {
            b'{' => at(src, next + 1) != b'{' && !Self::typed(src, start),
            b'd' => next_word(src, next) == b"do",
            b'(' => {
                let after = blanks_end(src, group_end(src, next));
                matches!(at(src, after), b'{') || next_word(src, after) == b"do" || at(src, after) == b':'
            }
            _ => false,
        };
        if literal {
            self.top().proc = true;
            return (Class::Proc, end);
        }
        (if stops(src, end) { Class::Constant } else { Class::Prefix }, end)
    }

    /// True where a type stands: after the `:` of a declaration.
    fn typed(src: &[u8], start: usize) -> bool {
        let before = src[..start].trim_ascii_end();
        before.ends_with(b":") || before.ends_with(b" of")
    }

    fn dot(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let operand = self.state.operand;
        if at(src, start + 1) != b'.' {
            let class = match operand {
                true if cut_off(src, start + 1) => Class::Postfix,
                true => Class::Dot,
                false => Class::Implicit,
            };
            return (class, start + 1);
        }
        let end = start + if at(src, start + 2) == b'.' { 3 } else { 2 };
        let class = match (operand, stops(src, end) || next_word(src, end) == b"then") {
            (true, true) => Class::Postfix,
            (true, false) => Class::Infix(Level::Range),
            (false, true) => Class::Constant,
            (false, false) => Class::Prefix,
        };
        (class, end)
    }
}

/// True when no value follows `end`, so what stands before it is complete.
fn stops(src: &[u8], end: usize) -> bool {
    let next = blanks_end(src, end);
    let after = at(src, next + 1);
    match at(src, next) {
        0 | b')' | b']' | b'}' | b',' | b';' | b'\n' | b'|' | b'?' | b'#' | b'=' => true,
        b':' => after != b':' && !starts_word(src, next + 1),
        b'.' => end == next && starts_word(src, next + 1),
        b'%' => after == b'}',
        b'-' => after == b'>',
        b'{' => after == b'%',
        _ => matches!(next_word(src, end), b"forall" | b"do" | b"of" | b"end"),
    }
}

/// True when a macro tag ends its arm at `end`, and with it the operator before
/// it: `{% if i > 0 %} | {% end %}`.
fn cut_off(src: &[u8], end: usize) -> bool {
    let next = blanks_end(src, end);
    src[next..].starts_with(b"{%") && matches!(control(src, next + 2), Some((b"end" | b"else" | b"elsif", _)))
}

/// True when the arm of the tag at `start` goes on with the value before it:
/// `{{name}}{% if value %} = {{value}}{% end %}`.
fn goes_on(src: &[u8], start: usize) -> bool {
    let close = src[start..].windows(2).position(|pair| pair == b"%}").map_or(src.len(), |found| start + found + 2);
    matches!(at(src, blanks_end(src, close)), b'=' | b':' | b'.' | b'|' | b'[' | b'?')
}

/// True when the `:` of a declaration follows.
fn declares(src: &[u8], end: usize) -> bool {
    let colon = blanks_end(src, end);
    colon > end && at(src, colon) == b':' && is_blank(at(src, colon + 1))
}

/// One past the `)` of the group at `start`.
fn group_end(src: &[u8], start: usize) -> usize {
    let mut depth = 0u32;
    for (end, byte) in src.iter().enumerate().skip(start).take(4096) {
        match byte {
            b'(' => depth += 1,
            b')' if depth == 1 => return end + 1,
            b')' => depth -= 1,
            _ => {}
        }
    }
    src.len()
}

fn flags_end(src: &[u8], end: usize) -> usize {
    end + src[end..].iter().take_while(|byte| matches!(byte, b'i' | b'm' | b'x')).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(src: &str) -> Vec<(Class, &str)> {
        let mut cutter = Cutter::default();
        let (mut tokens, mut start) = (Vec::new(), 0);
        while start < src.len() {
            let (class, end) = cutter.next(src.as_bytes(), start);
            assert!(end > start && end <= src.len(), "no progress at {start} in {src:?}");
            if !matches!(class, Class::Blank | Class::Comment) {
                tokens.push((class, &src[start..end]));
            }
            start = end;
        }
        tokens
    }

    fn count(src: &str, class: Class) -> usize {
        cut(src).into_iter().filter(|token| token.0 == class).count()
    }

    #[test]
    fn a_space_hands_arguments_to_a_method() {
        assert_eq!(count("foo -1; foo - 1; foo a; foo *b; foo * b; Foo -1; foo [1]; foo (1) + 2", Class::Argument), 5);
        assert_eq!(count("foo if a; foo do; end; foo unless b\nfoo.bar rescue c", Class::Argument), 0);
        assert_eq!(count("foo.bar a, x: 1; yield {1, 2}; puts :a; foo ::A; foo ->{ }; foo &.a; foo if: 1", Class::Argument), 7);
        assert_eq!(count("p yield; with a yield b", Class::Argument), 1);
        assert_eq!(count("a / b / c", Class::Infix(Level::Times)), 2);
        assert_eq!(count("a /b/, %w(c d); x % (y)", Class::Regex), 1);
    }

    #[test]
    fn a_brace_opens_a_block_or_a_tuple() {
        assert_eq!(count("foo { a }; foo(1) { |b| b }; x = {1, 2}; [] of {A, B}; return {a, b}", Class::Open(Bracket::Block)), 2);
        assert_eq!(count("->(x : A) { x }; -> { 1 }; ->(x : A) : B { x }; ->foo(A)", Class::Proc), 3);
        assert_eq!(count("foo { |a, (b, c)| a | b }", Class::Close(Bracket::Params)), 1);
    }

    #[test]
    fn a_colon_is_read_by_what_is_around_it() {
        use Class::*;
        let classes: Vec<Class> = cut("a ? :b : c").into_iter().map(|token| token.0).collect();
        assert_eq!(classes, [Name, Question, Symbol, Otherwise, Name]);
        assert_eq!(count("foo(a: 1, \"b\": 2); {if: 3}", Label), 3);
        assert_eq!(count("x : A::B = :c; def f(&block : A, B -> C) : D", Typed), 3);
        assert_eq!(count(":a? ; :[]=; :+; :\"a b\"; :a=", Symbol), 5);
    }

    #[test]
    fn a_type_ends_in_a_star_or_a_mark() {
        assert_eq!(count("x : Char*; y : String? = nil; f(A**, B*); a * b; z : A -> ; 1..", Class::Postfix), 6);
        assert_eq!(count("x == A ? b : c; a.b? ? 1 : 2", Class::Question), 2);
    }

    #[test]
    fn an_if_ends_a_statement_or_starts_a_block() {
        assert_eq!(count("return if a; b = c if d; e unless f; next while g", Class::Modifier), 4);
        assert_eq!(count("a = if b then c else d end", Class::Modifier), 0);
        assert_eq!(count("a.if; a.end; def end; end; x.class", Class::Keyword), 2);
    }

    #[test]
    fn a_newline_ends_what_is_complete() {
        assert_eq!(count("a +\nb\n  # c\n  .d\ne", Class::Newline), 1);
        assert_eq!(count("f(a,\nb\n)\nreturn\nx", Class::Newline), 2);
        assert_eq!(count("foo a,\n b\nfoo \\\n c\n", Class::Newline), 2);
    }

    #[test]
    fn reset_matches_default_cutter() {
        let first = b"class A\n  {% if flag?(:x) %}\n    def f(x : Int32)\n      \"hi #{x}\"\n    end\n  {% end %}\nend\n";
        let second = b"require \"./b\"\ngetter name : String\ndef g(y : Foo?)\n  y.bar\nend\n";
        let mut reused = Cutter::default();
        let mut pos = 0;
        while pos < first.len() {
            let (_, end) = reused.next(first, pos);
            pos = end;
        }
        reused.reset();
        let mut fresh = Cutter::default();
        let (mut a, mut b) = (Vec::new(), Vec::new());
        let mut pos = 0;
        while pos < second.len() {
            let tok = reused.next(second, pos);
            pos = tok.1;
            a.push(tok);
        }
        let mut pos = 0;
        while pos < second.len() {
            let tok = fresh.next(second, pos);
            pos = tok.1;
            b.push(tok);
        }
        assert_eq!(a, b);
    }

    #[test]
    fn strings_hand_out_the_code_in_them() {
        let texts = |src| cut(src).into_iter().map(|token| token.1).collect::<Vec<&str>>();
        assert_eq!(texts("\"a #{f(\"b\")} c\""), ["\"", "a ", "#{", "f", "(", "\"b\"", ")", "}", " c", "\""]);
        assert_eq!(texts("%(a (b) c); %q(#{); 'x'; '\\''"), ["%(a (b) c)", ";", "%q(#{)", ";", "'x'", ";", "'\\''"]);
        assert_eq!(texts("f <<-A, 1\n a\n A\nb"), ["f", " ", "<<-A", ",", "1", "\n a\n A", "\n", "b"]);
        assert_eq!(cut("\"a\nb"), [(Class::Broken, "\"a\nb")]);
    }

    #[test]
    fn a_macro_writes_names_and_blocks() {
        use Class::*;
        let classes: Vec<Class> = cut("def {{a}}_b=(c)").into_iter().map(|token| token.0).collect();
        assert_eq!(classes, [
            Keyword, Open(Bracket::Macro), Name, Close(Bracket::Macro), Tail, Open(Bracket::Call), Name, Close(Bracket::Call),
        ]);
        assert_eq!(count("{% if a %}\nb\n{% else %}\nc\n{% end %}", Control), 3);
        assert_eq!(count("x = {% if a %} 1 {% else %} 2 {% end %}\ny", Open(Bracket::Chosen)), 1);
        // One `end` closes the block both arms open.
        assert_eq!(count("{% if a %}\nif b\n{% else %}\nif c\n{% end %}\nd\nend\ne", Keyword), 2);
        // A value-position macro arm opening an unclosed block uses Inner/Tag so its
        // `{% end %}` does not prematurely terminate the block before the real `end`.
        let split = "x =\n  {% if a %}\n    {% for r in rs %}\n      f(r) do\n    {% end %}\n  {% else %}\n    begin\n  {% end %}\n    y\n  {% if a %}\n    {% for r in rs %}\n      end\n    {% end %}\n  {% else %}\n    end\n  {% end %}\n";
        assert_eq!(count(split, Open(Bracket::Chosen)), 0);
        let kws: Vec<&str> = cut(split).into_iter().filter(|t| t.0 == Keyword).map(|t| t.1).collect();
        assert_eq!(kws, ["in", "do", "in", "end"]);
        // Modifier `if` in a value-position macro arm does not open a block.
        assert_eq!(count("x = {% if a %} f if c {% else %} g {% end %}\n", Open(Bracket::Chosen)), 1);
    }
}
