//! What every token of Ruby is where it stands: whether a space hands arguments
//! to a method, `{` opens a block or a hash, `if` ends a statement or starts a
//! block. Both readers cut a file with this.
//!
//! `x /2` divides a local variable and hands a regular expression to a method,
//! so the cutter remembers which names a method has assigned, as Ruby does.

use std::collections::{HashSet, VecDeque};

use super::crystal_scan::{at, blanks_end, is_blank, line_end, mark_end, next_code, next_word, number_end, part_end};
use super::crystal_scan::{starts_word, text_stop, word_end, Level, Quotes, Stop};
use super::crystal_tokens::{Bracket, Class};
use super::ruby_scan::{block_comment, character, flags_end, global_end, heredoc, heredoc_closes, infix, is_endless};
use super::ruby_scan::{operator_name, percent, regex_closes, setter_end};

/// How many heredocs may begin on one line, and how many strings of a file may
/// miss their end before the rest is no longer searched for one.
const PATIENCE: usize = 32;

#[derive(Clone, PartialEq, Eq)]
enum Scope {
    /// The file, or a block that `end` closes.
    Block,
    Bracket(Bracket),
    /// A string with code in it, and whether it is a regular expression.
    Text(Quotes, bool),
}

struct Frame {
    scope: Scope,
    /// `while`, `until`, `for`: a `do` on the same line belongs to it.
    loops: bool,
    /// `for`: so does an `in`.
    each: bool,
    /// How many `?` wait for their `:`.
    ternaries: u32,
    /// A `->` waits for its body.
    proc: bool,
    /// What stands here declares: the parameters of a method or a block.
    declares: bool,
    /// What the state was before a heredoc.
    before: State,
    /// `(locals_base, locals_len)` saved when this frame opened.
    outer: Option<(usize, usize)>,
}

#[inline]
fn hash_bytes(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// What the last token asks of the next one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    /// `.`: a name follows, whatever it spells.
    Dot,
    /// `def`: so does the name of a method.
    Def,
    /// `alias`: two of them.
    Alias,
    /// The second of them, and the one after `undef`.
    Undef,
    /// `return`: a line break after it counts and an `if` belongs to it.
    Jump,
    /// `begin`, `else`: a line break after it counts.
    Header,
    /// `class`: a `<<` opens the one of an object.
    Class,
    /// `do`, `{`: a `|` opens the parameters.
    Block,
    /// A `,` outside any bracket.
    Comma,
    /// `Foo`: a constant that may still be a method.
    Constant,
    /// The end of a string: a `:` that touches it makes it a label.
    Text,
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

pub struct Cutter {
    frames: Vec<Frame>,
    state: State,
    /// A blank stands before the next token.
    spaced: bool,
    /// The name of a method goes on: `def self.`.
    defines: bool,
    /// The names in this statement are parameters or what a `rescue` binds.
    declares: bool,
    /// The names an `=` would store into.
    targets: Vec<(usize, usize)>,
    /// The local variables of the active scope stack as `(hash, start, end)` spans in `src`.
    locals: Vec<(u64, usize, usize)>,
    /// Start index in `locals` for the current `def`/`class`/`module` barrier.
    locals_base: usize,
    /// Heredocs that begin on the next line.
    waiting: VecDeque<Quotes>,
    /// The names of heredocs that no later line ends.
    endless: HashSet<Vec<u8>>,
    /// How many strings never closed.
    broken: usize,
}

impl Default for Cutter {
    fn default() -> Self {
        let mut cutter = Cutter {
            frames: Vec::new(),
            state: START,
            spaced: true,
            defines: false,
            declares: false,
            targets: Vec::new(),
            locals: Vec::new(),
            locals_base: 0,
            waiting: VecDeque::new(),
            endless: HashSet::new(),
            broken: 0,
        };
        cutter.push(Scope::Block);
        cutter
    }
}

impl Cutter {
    /// Reset state for a new file while retaining allocated scratch buffers.
    pub fn reset(&mut self) {
        self.frames.clear();
        self.state = START;
        self.spaced = true;
        self.defines = false;
        self.declares = false;
        self.targets.clear();
        self.locals.clear();
        self.locals_base = 0;
        self.waiting.clear();
        self.endless.clear();
        self.broken = 0;
        self.push(Scope::Block);
    }

    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let before = self.state;
        let (class, end, state) = self.cut(src, start);
        self.note(src, class, start, end);
        self.state = match (state, class) {
            (Some(state), _) => state,
            (None, Class::Blank | Class::Comment) => before,
            (None, _) => self.follow(src, class, &src[start..end]),
        };
        self.spaced = matches!(class, Class::Blank | Class::Comment | Class::Newline | Class::Argument);
        (class, end)
    }

    #[inline]
    fn has_local(&self, src: &[u8], word: &[u8]) -> bool {
        let h = hash_bytes(word);
        let len = word.len();
        self.locals[self.locals_base..]
            .iter()
            .any(|&(lh, ls, le)| lh == h && (le - ls) == len && &src[ls..le] == word)
    }

    #[inline]
    fn add_local(&mut self, src: &[u8], start: usize, end: usize) {
        let word = &src[start..end];
        let h = hash_bytes(word);
        let len = word.len();
        if !self.locals[self.locals_base..]
            .iter()
            .any(|&(lh, ls, le)| lh == h && (le - ls) == len && &src[ls..le] == word)
        {
            self.locals.push((h, start, end));
        }
    }

    /// Remembers the names that become variables.
    fn note(&mut self, src: &[u8], class: Class, start: usize, end: usize) {
        let State { operand, after, .. } = self.state;
        match class {
            Class::Name if !operand && after != After::Dot && after != After::Def => {
                if self.declares || self.top().declares || self.top().proc {
                    self.add_local(src, start, end);
                }
                self.targets.push((start, end));
            }
            Class::Label | Class::Omitted if self.top().declares || self.declares => {
                self.add_local(src, start, end - 1);
            }
            Class::Infix(Level::Assign) => {
                for i in 0..self.targets.len() {
                    let (s, e) = self.targets[i];
                    self.add_local(src, s, e);
                }
                self.targets.clear();
            }
            Class::Blank | Class::Comment | Class::Comma | Class::BareComma | Class::Prefix | Class::Postfix => {}
            Class::Open(Bracket::Group) | Class::Close(Bracket::Group) => {}
            _ => self.targets.clear(),
        }
    }

    /// The state after a token.
    fn follow(&mut self, src: &[u8], class: Class, word: &[u8]) -> State {
        let value = |callable: bool, after: After| State { operand: true, callable, start: false, after };
        let begins = |start: bool, after: After| State { operand: false, callable: false, start, after };
        match class {
            Class::Name | Class::Symbol | Class::Text if self.state.after == After::Alias => begins(false, After::Undef),
            Class::Name if matches!(self.state.after, After::Def | After::Undef) => value(false, After::Nothing),
            Class::Name if word[0].is_ascii_uppercase() => value(true, After::Constant),
            Class::Name => {
                let known = word[0] == b'$' || word == b"self" || self.has_local(src, word);
                value(!known || self.state.after == After::Dot, After::Nothing)
            }
            Class::StringClose => value(false, After::Text),
            Class::Close(Bracket::Params) => START,
            Class::Close(_) | Class::Postfix | Class::Omitted | Class::Constant | Class::Number => value(false, After::Nothing),
            Class::Instance | Class::Shared | Class::Symbol => value(false, After::Nothing),
            Class::Text | Class::Regex | Class::Broken => value(false, After::Nothing),
            Class::Newline | Class::Semicolon | Class::Comma => START,
            Class::BareComma => begins(true, After::Comma),
            Class::Open(Bracket::Block) => begins(true, After::Block),
            Class::Open(_) => START,
            Class::Dot | Class::Global if self.defines => begins(false, After::Def),
            Class::Dot | Class::Global => begins(false, After::Dot),
            Class::Declare => begins(false, After::Def),
            Class::LoopDo => begins(true, After::Header),
            Class::Keyword => match word {
                b"end" => value(false, After::Nothing),
                b"def" => begins(false, After::Def),
                b"alias" => begins(false, After::Alias),
                b"undef" => begins(false, After::Undef),
                b"class" => begins(false, After::Class),
                b"return" | b"break" | b"next" => begins(false, After::Jump),
                b"do" => begins(true, After::Block),
                b"begin" | b"else" | b"ensure" | b"rescue" | b"then" | b"case" => begins(true, After::Header),
                _ => begins(false, After::Nothing),
            },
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
        self.unbracketed() || self.within(Bracket::Group) || self.within(Bracket::Field)
    }

    /// True where a `,` belongs to no bracket.
    fn unbracketed(&self) -> bool {
        self.frames.last().is_some_and(|frame| {
            matches!(frame.scope, Scope::Block | Scope::Bracket(Bracket::Block | Bracket::Body))
        })
    }

    fn push(&mut self, scope: Scope) {
        let before = self.state;
        let (loops, each, proc) = (false, false, false);
        self.frames.push(Frame { scope, loops, each, ternaries: 0, proc, declares: false, before, outer: None });
    }

    fn open(&mut self, bracket: Bracket, end: usize) -> (Class, usize) {
        let inherits = bracket == Bracket::Group && (self.top().declares || self.top().proc);
        let declares = inherits || bracket == Bracket::Params || bracket == Bracket::Call && self.defines;
        // The parameters of a method end its name.
        self.defines &= bracket != Bracket::Call;
        self.push(Scope::Bracket(bracket));
        if matches!(bracket, Bracket::Block | Bracket::Body) {
            self.top().outer = Some((self.locals_base, self.locals.len()));
        }
        self.top().declares = declares;
        (Class::Open(bracket), end)
    }

    fn block(&mut self) -> Class {
        self.push(Scope::Block);
        Class::Keyword
    }

    /// `end` closes the block around it, and what never closed in that block.
    fn end(&mut self) {
        let block = self.frames.iter().rposition(|frame| frame.scope == Scope::Block);
        if let Some(at) = block.filter(|at| *at > 0) {
            if let Some((base, len)) = self.frames.drain(at..).find_map(|frame| frame.outer) {
                self.locals.truncate(len);
                self.locals_base = base;
            }
        }
    }

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        if matches!(self.top().scope, Scope::Text(..)) {
            return self.text(src, start);
        }
        let first = start == 0 || src[start - 1] == b'\n';
        let (class, end) = match at(src, start) {
            b'\n' if !self.waiting.is_empty() => return self.heredoc(src, start),
            b'\n' => self.newline(src, start),
            b'=' if first && block_comment(src, start).is_some() => {
                (Class::Comment, block_comment(src, start).unwrap_or(src.len()))
            }
            b'_' if first && src[start..line_end(src, start)].trim_ascii_end() == b"__END__" => (Class::Comment, src.len()),
            byte if is_blank(byte)
                || (byte == b'\\'
                    && (at(src, start + 1) == b'\n'
                        || (at(src, start + 1) == b'\r' && at(src, start + 2) == b'\n'))) =>
            {
                let end = blanks_end(src, start);
                if self.takes(src, end) {
                    self.declares |= self.defines;
                    self.defines = false;
                    (Class::Argument, end)
                } else {
                    (Class::Blank, end)
                }
            }
            b'#' => (Class::Comment, line_end(src, start)),
            0xef if start == 0 && src.starts_with(b"\xef\xbb\xbf") => (Class::Blank, 3),
            b')' | b']' | b'}' | b'|' if self.closes(src, start) => self.close(start),
            _ => match self.state.after {
                After::Def | After::Alias | After::Undef => self.defined(src, start),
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
            b'\'' => self.string(src, start, Quotes { code: false, ..Quotes::same(b'\'') }, one),
            b'0'..=b'9' => (Class::Number, number_end(src, start)),
            b'(' => self.open(if touches || operand && self.defines { Bracket::Call } else { Bracket::Group }, one),
            b'[' => self.open(if operand { Bracket::Index } else { Bracket::Array }, one),
            b'{' if std::mem::take(&mut self.top().proc) => self.open(Bracket::Body, one),
            b'{' => self.open(if operand { Bracket::Block } else { Bracket::Tuple }, one),
            // `a, = b`
            b',' if self.unbracketed() && operand && infix(src, blanks_end(src, one)).is_some_and(|(level, end)| {
                level == Level::Assign && end == blanks_end(src, one) + 1
            }) =>
            {
                (Class::Postfix, one)
            }
            b',' => {
                self.top().ternaries = 0;
                (if self.unbracketed() { Class::BareComma } else { Class::Comma }, one)
            }
            b';' => {
                self.settle();
                (Class::Semicolon, one)
            }
            b'@' if at(src, one) == b'@' => (Class::Shared, part_end(src, start + 2)),
            b'@' => (Class::Instance, part_end(src, one)),
            b'$' => {
                let end = global_end(src, start).min(src.len());
                (if starts_word(src, one) { Class::Name } else { Class::Constant }, end)
            }
            _ if starts_word(src, start) => self.word(src, start),
            _ => self.operator(src, start),
        }
    }

    /// Ends what a line or a `;` ends.
    fn settle(&mut self) {
        let top = self.top();
        (top.ternaries, top.proc, top.loops) = (0, false, false);
        (self.defines, self.declares) = (false, false);
    }

    /// A line break ends a statement when what stands before it is complete
    /// and the next line does not go on with it.
    fn newline(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = start + 1;
        let waits = matches!(self.state.after, After::Header | After::Jump | After::Block);
        if !self.states() || !(self.state.operand || waits) {
            return (Class::Blank, end);
        }
        let next = next_code(src, end);
        if self.state.after == After::Block && at(src, next) == b'|' {
            return (Class::Blank, next);
        }
        let goes_on = match (at(src, next), at(src, next + 1)) {
            (b'.', after) => after != b'.',
            (b'&', after) => matches!(after, b'.' | b'&'),
            (b'|', after) => after == b'|',
            (b':', after) => self.top().ternaries > 0 && is_blank(after),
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
        let State { operand, callable, after: last, .. } = self.state;
        let (byte, after) = (at(src, next), at(src, next + 1));
        if self.defines {
            return operand && (starts_word(src, next) || matches!(byte, b'*' | b'&') || byte == b'.' && after == b'.');
        }
        if !operand || !callable || self.within(Bracket::Params) {
            return false;
        }
        let tight = !is_blank(after) && !matches!(after, b'\n' | b'=' | 0);
        let sure = last != After::Constant;
        match byte {
            b'"' | b'\'' | b'0'..=b'9' | b'@' | b'$' => true,
            b'`' | b'(' | b'[' => sure,
            b'-' if after == b'>' => true,
            b'-' | b'+' | b'~' => sure && tight,
            b'!' => sure && tight && after != b'~',
            b'*' => sure && tight && !(after == b'*' && matches!(at(src, next + 2), b' ' | b'=' | b'\n')),
            b'&' => sure && tight && !matches!(after, b'&' | b'.'),
            b'/' => sure && tight && regex_closes(src, next),
            b'%' => sure && tight && percent(src, next).is_some(),
            b'<' => self.begins(src, next).is_some(),
            b':' if after == b':' => sure && starts_word(src, next + 2),
            b':' => !is_blank(after) && after != b'\n' && self.top().ternaries == 0,
            _ if starts_word(src, next) => {
                let end = word_end(src, next);
                if at(src, end) == b':' && at(src, end + 1) != b':' {
                    return self.top().ternaries == 0;
                }
                !matches!(
                    &src[next..end],
                    b"if" | b"unless" | b"while" | b"until" | b"rescue" | b"ensure" | b"do" | b"then" | b"in" | b"end" | b"else"
                        | b"elsif" | b"when" | b"and" | b"or"
                )
            }
            _ => false,
        }
    }

    /// The name of a method, after `def` or after the `.` of `def self.`.
    fn defined(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        self.defines = self.state.after == After::Def;
        if let Some(end) = operator_name(src, start) {
            return (Class::Name, end);
        }
        if !starts_word(src, start) {
            return self.token(src, start);
        }
        let end = mark_end(src, part_end(src, start));
        (Class::Name, setter_end(src, end).unwrap_or(end))
    }

    fn field(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if starts_word(src, start) {
            return (Class::Name, word_end(src, start));
        }
        match operator_name(src, start) {
            Some(end) => (Class::Name, end),
            None => self.token(src, start),
        }
    }

    fn word(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = word_end(src, start);
        if at(src, end) == b':' && at(src, end + 1) != b':' && !self.state.operand && self.top().ternaries == 0 {
            return (if self.omits(src, end + 1) { Class::Omitted } else { Class::Label }, end + 1);
        }
        (self.reserved(src, &src[start..end], end), end)
    }

    /// True when no value follows the label that ends at `end`.
    fn omits(&self, src: &[u8], end: usize) -> bool {
        let next = blanks_end(src, end);
        match at(src, next) {
            b',' | b')' | b']' | b'}' | b'|' | b';' | 0 => true,
            b'\n' | b'#' => self.states() || matches!(at(src, next_code(src, next)), b',' | b')' | b']' | b'}' | b'|'),
            _ => next_word(src, end) == b"then",
        }
    }

    /// What a word is where it stands.
    fn reserved(&mut self, src: &[u8], word: &[u8], end: usize) -> Class {
        let State { operand, after, .. } = self.state;
        match word {
            b"nil" | b"true" | b"false" | b"redo" | b"retry" | b"__FILE__" | b"__LINE__" | b"__ENCODING__" => Class::Constant,
            b"if" | b"unless" | b"while" | b"until" | b"rescue" if operand || after == After::Jump => Class::Modifier,
            b"if" | b"unless" | b"case" | b"begin" => self.block(),
            b"while" | b"until" | b"for" => {
                let class = self.block();
                let each = word == b"for";
                (self.top().loops, self.top().each, self.declares) = (true, each, each);
                class
            }
            b"class" | b"module" => {
                let class = self.block();
                let saved = (self.locals_base, self.locals.len());
                self.top().outer = Some(saved);
                self.locals_base = saved.1;
                class
            }
            b"def" if is_endless(src, end) => Class::Declare,
            b"def" => {
                let class = self.block();
                let saved = (self.locals_base, self.locals.len());
                self.top().outer = Some(saved);
                self.locals_base = saved.1;
                class
            }
            b"do" if self.top().loops => {
                self.settle();
                Class::LoopDo
            }
            b"do" => {
                self.settle();
                let class = self.block();
                self.top().outer = Some((self.locals_base, self.locals.len()));
                class
            }
            b"end" => {
                self.end();
                Class::Keyword
            }
            b"else" | b"elsif" | b"when" | b"then" | b"ensure" => {
                self.settle();
                Class::Keyword
            }
            b"rescue" => {
                self.settle();
                self.declares = true;
                Class::Keyword
            }
            b"in" if operand && !self.top().each => Class::Infix(Level::Words),
            b"in" => {
                self.declares = !std::mem::take(&mut self.top().each);
                Class::Keyword
            }
            b"and" | b"or" => Class::Infix(Level::Words),
            b"not" if !operand => Class::Not,
            b"return" | b"break" | b"next" | b"alias" | b"undef" => Class::Keyword,
            _ => Class::Name,
        }
    }

    /// Opens a string, or takes it whole when there is no code in it.
    fn string(&mut self, src: &[u8], start: usize, mut quotes: Quotes, from: usize) -> (Class, usize) {
        let regex = at(src, start) == b'/' || src[start..].starts_with(b"%r");
        let stop = if self.broken < PATIENCE { text_stop(src, from, &mut quotes, false) } else { Stop::End };
        match stop {
            Stop::Close(_, end) if regex => (Class::Regex, flags_end(src, end)),
            Stop::Close(_, end) if self.labels(src, end) && matches!(at(src, start), b'"' | b'\'') => (Class::Label, end + 1),
            Stop::Close(_, end) => (Class::Text, end),
            Stop::Code(_) => {
                quotes.depth = 0;
                self.push(Scope::Text(quotes, regex));
                (Class::StringOpen, from)
            }
            // What never closes costs its line and not the file.
            Stop::End => {
                self.broken += 1;
                (Class::Broken, line_end(src, start).max(from))
            }
        }
    }

    /// True when the `:` that makes a string a label stands at `end`.
    fn labels(&mut self, src: &[u8], end: usize) -> bool {
        at(src, end) == b':' && at(src, end + 1) != b':' && self.top().ternaries == 0
    }

    /// The heredoc that begins at `start`, when a line ends it.
    fn begins(&mut self, src: &[u8], start: usize) -> Option<(Quotes, usize)> {
        let (quotes, end) = heredoc(src, start)?;
        let word = quotes.heredoc.as_ref()?;
        if self.endless.contains(word) {
            return None;
        }
        if !heredoc_closes(src, end, word) {
            self.endless.insert(word.clone());
            return None;
        }
        Some((quotes, end))
    }

    /// The body of a heredoc, from the line break before it on.
    fn heredoc(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        let State { operand, start: begins, after, .. } = self.state;
        let Some(mut quotes) = self.waiting.pop_front() else { return (Class::Other, start + 1, None) };
        match text_stop(src, start + 1, &mut quotes, false) {
            Stop::Close(_, end) => (Class::Comment, end, None),
            Stop::Code(_) => {
                quotes.depth = 0;
                self.push(Scope::Text(quotes, false));
                let leads = !operand && (!begins || after == After::Comma);
                (if leads { Class::LeadOpen } else { Class::HeredocOpen }, start + 1, None)
            }
            Stop::End => (Class::Broken, src.len(), None),
        }
    }

    /// The inside of a string with code in it.
    fn text(&mut self, src: &[u8], start: usize) -> (Class, usize, Option<State>) {
        let Scope::Text(quotes, regex) = &mut self.top().scope else { return (Class::Other, start + 1, None) };
        match text_stop(src, start, quotes, false) {
            Stop::Close(from, end) if from == start => {
                let (body, end) = (quotes.heredoc.is_some(), if *regex { flags_end(src, end) } else { end });
                let frame = self.frames.pop();
                (Class::StringClose, end, frame.filter(|_| body).map(|frame| frame.before))
            }
            Stop::Close(from, _) => (Class::StringText, from, None),
            Stop::Code(code) if code > start => (Class::StringText, code, None),
            Stop::Code(_) => {
                let (class, end) = self.open(Bracket::Field, start + 2);
                (class, end, None)
            }
            Stop::End => (Class::Broken, src.len(), None),
        }
    }

    fn closes(&self, src: &[u8], start: usize) -> bool {
        match self.frames.last().map(|frame| &frame.scope) {
            Some(Scope::Bracket(bracket)) => src[start..].starts_with(bracket.closer()),
            _ => false,
        }
    }

    fn close(&mut self, start: usize) -> (Class, usize) {
        match self.frames.pop() {
            Some(Frame { scope: Scope::Bracket(bracket), outer, .. }) => {
                if let Some((base, len)) = outer {
                    self.locals.truncate(len);
                    self.locals_base = base;
                }
                (Class::Close(bracket), start + 1)
            }
            _ => (Class::Other, start + 1),
        }
    }

    fn operator(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let State { operand, after, .. } = self.state;
        let rest = &src[start..];
        let next = at(src, start + 1);
        match rest[0] {
            // `{ || a }`
            b'|' if after == After::Block && next == b'|' => return (Class::Blank, start + 2),
            b'|' if after == After::Block => return self.open(Bracket::Params, start + 1),
            b':' => return self.colon(src, start),
            b'-' if next == b'>' => {
                self.top().proc = true;
                return (Class::Proc, start + 2);
            }
            b'.' => return self.dot(src, start),
            b'&' if operand && next == b'.' => return (Class::Dot, start + 2),
            b'?' if operand => {
                self.top().ternaries += 1;
                return (Class::Question, start + 1);
            }
            b'?' => return character(src, start).map_or((Class::Other, start + 1), |end| (Class::Text, end)),
            // `rescue => error`
            b'=' if !operand && next == b'>' => return (Class::Prefix, start + 2),
            b'<' if after == After::Class && next == b'<' => return (Class::Prefix, start + 2),
            b'<' if !operand && self.waiting.len() < PATIENCE => {
                if let Some((quotes, end)) = self.begins(src, start) {
                    self.waiting.push_back(quotes);
                    return (Class::Text, end);
                }
            }
            b'/' if !operand => return self.string(src, start, Quotes::same(b'/'), start + 1),
            b'%' if !operand => {
                if let Some((quotes, end)) = percent(src, start) {
                    return self.string(src, start, quotes, end);
                }
            }
            b'&' | b'*' if !operand => {
                let end = start + if rest.starts_with(b"**") { 2 } else { 1 };
                let next = at(src, blanks_end(src, end));
                let alone = matches!(next, b')' | b']' | b'}' | b',' | b'|' | b';' | b'=' | b'\n' | 0) || next == b'{' && self.top().proc;
                return (if alone { Class::Constant } else { Class::Prefix }, end);
            }
            b'-' | b'+' | b'!' | b'~' | b'^' if !operand => return (Class::Prefix, start + 1),
            _ => {}
        }
        infix(src, start).map_or((Class::Other, start + 1), |(level, end)| (Class::Infix(level), end))
    }

    fn colon(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let State { operand, after, .. } = self.state;
        let path = at(src, start + 1) == b':';
        let next = start + if path { 2 } else { 1 };
        match (path, operand) {
            (true, true) => return (Class::Dot, next),
            (true, false) => return (Class::Global, next),
            (false, true) if self.top().ternaries > 0 => {
                self.top().ternaries -= 1;
                return (Class::Otherwise, next);
            }
            (false, true) if after == After::Text && !self.spaced => return (Class::Named, next),
            (false, true) => return (Class::Other, next),
            (false, false) => {}
        }
        match at(src, next) {
            quote @ (b'"' | b'\'') => {
                let quotes = Quotes { code: quote == b'"', ..Quotes::same(quote) };
                return match self.string(src, next, quotes, next + 1) {
                    (Class::Text | Class::Label, end) => (Class::Symbol, end),
                    other => other,
                };
            }
            b'@' => return (Class::Symbol, part_end(src, next + 1 + usize::from(at(src, next + 1) == b'@'))),
            b'$' => return (Class::Symbol, global_end(src, next).min(src.len())),
            _ => {}
        }
        if starts_word(src, next) {
            let end = mark_end(src, part_end(src, next));
            let assigns = at(src, end) == b'=' && !matches!(at(src, end + 1), b'>' | b'=' | b'~');
            return (Class::Symbol, end + usize::from(assigns));
        }
        operator_name(src, next).map_or((Class::Other, next), |end| (Class::Symbol, end))
    }

    fn dot(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let operand = self.state.operand;
        if at(src, start + 1) != b'.' {
            return (if operand { Class::Dot } else { Class::Other }, start + 1);
        }
        let end = start + if at(src, start + 2) == b'.' { 3 } else { 2 };
        let class = match (operand, stops(src, end)) {
            (true, true) => Class::Postfix,
            (true, false) => Class::Infix(Level::Range),
            (false, true) => Class::Constant,
            (false, false) => Class::Prefix,
        };
        (class, end)
    }
}

/// True when no value follows `end`, so the range before it has no end.
fn stops(src: &[u8], end: usize) -> bool {
    let next = blanks_end(src, end);
    match at(src, next) {
        0 | b')' | b']' | b'}' | b',' | b';' | b'\n' | b'|' | b'#' | b'=' => true,
        b'?' => is_blank(at(src, next + 1)),
        b'&' => at(src, next + 1) == b'&',
        _ => matches!(next_word(src, end), b"then" | b"do" | b"if" | b"unless" | b"and" | b"or" | b"end"),
    }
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

    fn classes(src: &str) -> Vec<Class> {
        cut(src).into_iter().map(|token| token.0).collect()
    }

    fn count(src: &str, class: Class) -> usize {
        classes(src).into_iter().filter(|cut| *cut == class).count()
    }

    #[test]
    fn a_space_hands_arguments_to_a_method_and_not_to_a_variable() {
        assert_eq!(count("foo -1; foo - 1; foo a; foo *b; foo * b; foo [1]; foo (1) + 2; foo :a; foo %w[a]", Class::Argument), 7);
        assert_eq!(count("foo = 1; foo -1; foo [1]; foo /2; foo.bar -1", Class::Argument), 1);
        assert_eq!(count("def f(foo) foo -1 end; foo -1", Class::Argument), 1);
        assert_eq!(count("foo if a; foo do; end; foo and b; foo.bar rescue c", Class::Argument), 0);
        assert_eq!(count("xs.each { |a, (b, c)| a -1; b -1; c -1; d -1 }", Class::Argument), 1);
    }

    #[test]
    fn a_brace_opens_a_block_or_a_hash() {
        assert_eq!(count("foo { a }; foo(1) { |b| b }; x = {a: 1}; foo.bar do |b| b end", Class::Open(Bracket::Block)), 2);
        assert_eq!(count("-> { 1 }; ->(x) { x }; -> x, y { x }", Class::Open(Bracket::Body)), 3);
        assert_eq!(count("foo { |a, b = 1| a | b }; foo do\n|c| end", Class::Close(Bracket::Params)), 2);
    }

    #[test]
    fn reset_matches_default_cutter() {
        let first = "x = <<~TXT\n  hello #{a + 1}\nTXT\ndef f(y); y / 2; end\n";
        let second = "class A\n  def m(z); \"#{z}\"; end\nend\n";
        let mut reused = Cutter::default();
        let mut pos = 0;
        while pos < first.len() {
            let (_, end) = reused.next(first.as_bytes(), pos);
            pos = end;
        }
        reused.reset();
        let mut fresh = Cutter::default();
        let mut pos = 0;
        while pos < second.len() {
            let a = reused.next(second.as_bytes(), pos);
            let b = fresh.next(second.as_bytes(), pos);
            assert_eq!(a, b);
            pos = a.1;
        }
    }

    #[test]
    fn block_locals_do_not_leak_past_block_end() {
        // Parameters and new locals in `do ... end` and `{ ... }` stay scoped to the block,
        // while outer locals remain visible inside the block.
        assert_eq!(count("xs.each do |attribute| attribute -1 end; attribute -1", Class::Argument), 1);
        assert_eq!(count("xs.each { |item| item -1 }; item -1", Class::Argument), 1);
        assert_eq!(count("outer = 1; xs.each do |inner| outer -1; inner -1 end; outer -1; inner -1", Class::Argument), 1);
        // After a block parameter of the same name closes, a command call still parses.
        assert_eq!(count("xs.each do |k, attr| attr end; attr :a, :b", Class::Argument), 1);
    }

    #[test]
    fn a_colon_is_read_by_what_is_around_it() {
        use Class::*;
        assert_eq!(classes("a ? :b : c"), [Name, Question, Symbol, Otherwise, Name]);
        assert_eq!(count("foo(a: 1, \"b\": 2); {if: 3}", Label), 3);
        assert_eq!(count("foo(a:, b:); {c:}; x = {d:\n}", Omitted), 4);
        assert_eq!(count(":a? ; :[]=; :+; :\"a b\"; :a=", Symbol), 5);
    }

    #[test]
    fn an_if_ends_a_statement_or_starts_a_block() {
        assert_eq!(count("return if a; b = c if d; e unless f; next while g", Class::Modifier), 4);
        assert_eq!(count("a = if b then c else d end", Class::Modifier), 0);
        assert_eq!(count("while a do b end; until c do d end", Class::LoopDo), 2);
        assert_eq!(count("a.if; a.end; def end; end; x.class", Class::Keyword), 2);
        assert_eq!(count("a and b or not c", Class::Infix(Level::Words)), 2);
    }

    #[test]
    fn a_def_with_an_equals_sign_has_no_end() {
        assert_eq!(count("def a = 1; def b(c) = c; def self.d = 2; private def e() = 3", Class::Declare), 4);
        assert_eq!(count("def a=(b) end; def a(b = 1) end; def ==(b) end; def a b = 1; end", Class::Declare), 0);
        assert_eq!(cut("def a=(b)")[1], (Class::Name, "a="));
    }

    #[test]
    fn a_newline_ends_what_is_complete() {
        assert_eq!(count("a +\nb\n  # c\n  .d\ne", Class::Newline), 1);
        assert_eq!(count("f(a,\nb\n)\nreturn\nx", Class::Newline), 2);
        assert_eq!(count("a\n  &.b\n  && c\nd", Class::Newline), 1);
    }

    #[test]
    fn a_slash_or_a_percent_opens_a_literal_where_a_value_is_missing() {
        assert_eq!(count("a = 1; a / b / c; d.e / 2", Class::Infix(Level::Times)), 3);
        assert_eq!(count("a =~ /b\n c/x; if /d/; end; foo /e/; %r{f}i", Class::Regex), 4);
        assert_eq!(count("a % b; x = 5 %(y)", Class::Infix(Level::Times)), 2);
        assert_eq!(count("%w(a b); %i[c d]; %q!e!; ?f; ?\\n; %(g (h) i)", Class::Text), 6);
    }

    #[test]
    fn strings_hand_out_the_code_in_them() {
        let texts = |src| cut(src).into_iter().map(|token| token.1).collect::<Vec<&str>>();
        assert_eq!(texts("\"a #{f(\"b\")} c\""), ["\"", "a ", "#{", "f", "(", "\"b\"", ")", "}", " c", "\""]);
        assert_eq!(texts("'#{a}'; %q(#{b})"), ["'#{a}'", ";", "%q(#{b})"]);
        // What never closes costs its line.
        assert_eq!(cut("\"a\nb"), [(Class::Broken, "\"a"), (Class::Newline, "\n"), (Class::Name, "b")]);
    }

    #[test]
    fn a_heredoc_starts_on_the_next_line() {
        use Class::*;
        assert_eq!(classes("f(<<~A, <<~'B')\n a\n A\n #{b}\n B\nc"), [
            Name, Open(Bracket::Call), Text, Comma, Text, Close(Bracket::Call), Newline, Name,
        ]);
        assert_eq!(classes("a = <<~A\n #{b}\n A\nc"), [
            Name, Infix(Level::Assign), Text, HeredocOpen, StringText, Open(Bracket::Field), Name, Close(Bracket::Field),
            StringText, StringClose, Newline, Name,
        ]);
        assert_eq!(count("f <<~A,\n #{b}\n A\n  c", LeadOpen), 1);
        // Without a line that ends it, it is a shift.
        assert_eq!(count("a <<B; a = [] <<B", Infix(Level::Shift)), 2);
    }
}
