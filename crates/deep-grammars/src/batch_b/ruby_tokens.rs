//! What every token of Ruby is where it stands: whether a space hands arguments
//! to a method, `{` opens a block or a hash, `if` ends a statement or starts a
//! block. Both readers cut a file with this.
//!
//! `x /2` divides a local variable and hands a regular expression to a method,
//! so the cutter remembers which names a method has assigned, as Ruby does.

use std::collections::{HashSet, VecDeque};

use super::crystal_scan::{at, blanks_end, is_blank, line_end, mark_end, next_word, part_end, starts_word, text_stop, Level};
use super::crystal_scan::{Quotes, Stop};
use super::crystal_tokens::{Bracket, Class};
use super::ruby_scan::{flags_end, global_end, heredoc, heredoc_closes, operator_name};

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
    /// The names of the method around this one.
    outer: Option<HashSet<Vec<u8>>>,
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
    /// The local variables of the method.
    locals: HashSet<Vec<u8>>,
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
            locals: HashSet::new(),
            waiting: VecDeque::new(),
            endless: HashSet::new(),
            broken: 0,
        };
        cutter.push(Scope::Block);
        cutter
    }
}

impl Cutter {
    /// The state after a token.
    fn follow(&mut self, class: Class, word: &[u8]) -> State {
        let value = |callable: bool, after: After| State { operand: true, callable, start: false, after };
        let begins = |start: bool, after: After| State { operand: false, callable: false, start, after };
        match class {
            Class::Name | Class::Symbol | Class::Text if self.state.after == After::Alias => begins(false, After::Undef),
            Class::Name if matches!(self.state.after, After::Def | After::Undef) => value(false, After::Nothing),
            Class::Name if word[0].is_ascii_uppercase() => value(true, After::Constant),
            Class::Name => {
                let known = word[0] == b'$' || word == b"self" || self.locals.contains(word);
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
            if let Some(outer) = self.frames.drain(at..).find_map(|frame| frame.outer) {
                self.locals = outer;
            }
        }
    }

    /// Opens a string, or takes it whole when there is no code in it.
    fn string(&mut self, src: &[u8], start: usize, mut quotes: Quotes, from: usize) -> (Class, usize) {
        let regex = at(src, start) == b'/' || src[start..].starts_with(b"%r");
        let stop = if self.broken < PATIENCE { text_stop(src, from, &mut quotes.clone(), false) } else { Stop::End };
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
        let Some(quotes) = self.waiting.pop_front() else { return (Class::Other, start + 1, None) };
        match text_stop(src, start + 1, &mut quotes.clone(), false) {
            Stop::Close(_, end) => (Class::Comment, end, None),
            Stop::Code(_) => {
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
            Some(Frame { scope: Scope::Bracket(bracket), .. }) => (Class::Close(bracket), start + 1),
            _ => (Class::Other, start + 1),
        }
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
