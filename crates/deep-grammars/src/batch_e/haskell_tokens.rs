//! Where each Haskell token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! The columns of a Haskell program open and close its blocks. The report says
//! how in two parts: the columns decide at the start of a line, and a block
//! also ends before a token that cannot go on with it. A cutter cannot ask the
//! grammar what it could go on with, so it keeps for each block what is still
//! open in it: the `if` that waits for its `then`, a guard that waits for its
//! `=`, the brackets around it.
//!
//! Where a block opens or closes and where a line of it ends stand tokens with
//! no bytes, right after the token before. [`Cutter::owes`] says how many of
//! them come next.

use std::collections::VecDeque;

use super::haskell_scan::{
    at, character, character_end, column_after, is_symbol, number_end, operator_end, quoted_end, scan_extensions,
    starts_constructor, starts_word, string_end, style, trivia_end, word_end, Style, EXT_ARROWS, EXT_LABELS, EXT_QUOTES,
    EXT_RECURSIVE, EXT_SPLICES, EXT_UNBOXED,
};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// Ends a line of a block. It has no bytes, or it is a `;`.
    Semicolon,
    Name,
    /// A name with a capital letter, with the modules before it.
    Constructor,
    /// A number, a character, a text, `_`.
    Constant,
    /// Text that never closes.
    Broken,
    Keyword,
    Open(Bracket),
    Close(Bracket),
    Operator,
    /// `!x`, `~x`, `$x` in Template Haskell, `?x`
    Prefix,
    /// The `@` before a type that is an argument.
    TypeAt,
    /// The `@` of `name@pattern`.
    As,
    Comma,
    Equals,
    Bar,
    Arrow,
    LeftArrow,
    DoubleArrow,
    Colons,
    Lambda,
    Dots,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// `(a)`, `(# a #)`
    Group,
    List,
    /// `T {a = 1}`
    Record,
    /// `[| a |]`
    Quote,
    /// The lines after `where`, `let`, `do`, `of`.
    Block,
}

/// What the lines of a block are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The lines of the file.
    File,
    Where,
    Let,
    Do,
    Of,
    /// The guards after an `if`.
    Guards,
    /// No block, but a bracket.
    Inside,
}

struct Frame {
    bracket: Bracket,
    mode: Mode,
    /// Where the lines stand; 0 in braces.
    column: u32,
    /// What closes it.
    closer: &'static [u8],
    /// The `if` without a `then`, the `case` without an `of`.
    ifs: u32,
    cases: u32,
    /// The `\` without a `->`.
    lambdas: u32,
    /// Between a `|` and its `=` or `->`.
    guard: bool,
    /// The `=` or the `->` of this line has been read.
    bound: bool,
    /// A type is being read.
    typing: bool,
    /// A line starts here.
    start: bool,
}

impl Frame {
    fn new(bracket: Bracket, mode: Mode, column: u32, closer: &'static [u8]) -> Frame {
        let mut frame =
            Frame { bracket, mode, column, closer, ifs: 0, cases: 0, lambdas: 0, guard: false, bound: false, typing: false, start: true };
        frame.begin();
        frame
    }

    fn begin(&mut self) {
        (self.ifs, self.cases, self.lambdas) = (0, 0, 0);
        (self.guard, self.bound, self.typing, self.start) = (false, false, false, true);
    }

    /// True for a block that no brace closes.
    fn implicit(&self) -> bool {
        self.bracket == Bracket::Block && self.closer.is_empty()
    }
}

/// The extensions that change what a token is.
#[derive(Default)]
struct Extensions {
    splices: bool,
    quotes: bool,
    unboxed: bool,
    recursive: bool,
    arrows: bool,
    labels: bool,
}

/// The word at `start`, if one starts there.
fn word_at(src: &[u8], start: usize) -> &[u8] {
    if starts_word(src, start) { &src[start..word_end(src, start)] } else { b"" }
}

/// Past this many open brackets and blocks a word opens no block any more.
const MAX_FRAMES: usize = 512;

/// The next token that means something.
struct Next {
    start: usize,
    column: u32,
    fresh: bool,
}

pub struct Cutter {
    frames: Vec<Frame>,
    /// Tokens with no bytes that stand before the next one.
    queue: VecDeque<Class>,
    /// The block that the last word opens.
    opening: Option<Mode>,
    /// The same, if a brace opens it.
    braced: Option<Mode>,
    /// A line of the head of the file: `module`, `import`.
    header: bool,
    /// A `let` has just closed, so the next `in` is its own.
    released: bool,
    last: Class,
    /// The last token ends a value.
    operand: bool,
    /// A blank stands before the next token.
    spaced: bool,
    /// The last word was a `\`.
    lambda: bool,
    column: u32,
    style: Style,
    extensions: Extensions,
}

impl Default for Cutter {
    fn default() -> Self {
        Cutter {
            frames: vec![Frame::new(Bracket::Block, Mode::File, 0, b"")],
            queue: VecDeque::new(),
            opening: None,
            braced: None,
            header: false,
            released: false,
            last: Class::Semicolon,
            operand: false,
            spaced: true,
            lambda: false,
            column: 1,
            style: Style::Plain,
            extensions: Extensions::default(),
        }
    }
}

impl Cutter {
    /// Resets the cutter for a new file while reusing its frame and queue buffers.
    pub fn reset(&mut self) {
        self.frames.clear();
        self.frames.push(Frame::new(Bracket::Block, Mode::File, 0, b""));
        self.queue.clear();
        self.opening = None;
        self.braced = None;
        self.header = false;
        self.released = false;
        self.last = Class::Semicolon;
        self.operand = false;
        self.spaced = true;
        self.lambda = false;
        self.column = 1;
        self.style = Style::Plain;
        self.extensions = Extensions::default();
    }

    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if let Some(class) = self.queue.pop_front() {
            self.last = class;
            return (class, start);
        }
        if start == 0 {
            self.begin(src);
        }
        if let Some((end, remark)) = trivia_end(src, start, self.style) {
            self.column = column_after(self.column, &src[start..end]);
            self.spaced = true;
            return (if remark { Class::Comment } else { Class::Blank }, end);
        }
        if self.top().column == 0 && self.top().mode == Mode::File {
            self.top().column = self.column;
        }
        let (class, end) = self.cut(src, start);
        self.follow(class, &src[start..end]);
        self.column = column_after(self.column, &src[start..end]);
        self.spaced = false;
        self.settle(src, end);
        (class, end)
    }

    /// How many tokens with no bytes come next.
    pub fn owes(&self) -> usize {
        self.queue.len()
    }

    fn begin(&mut self, src: &[u8]) {
        self.style = style(src);
        let mask = scan_extensions(src);
        self.extensions = Extensions {
            splices: mask & EXT_SPLICES != 0,
            quotes: mask & EXT_QUOTES != 0,
            unboxed: mask & EXT_UNBOXED != 0,
            recursive: mask & EXT_RECURSIVE != 0,
            arrows: mask & EXT_ARROWS != 0,
            labels: mask & EXT_LABELS != 0,
        };
    }

    fn top(&mut self) -> &mut Frame {
        // The block of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    /// The nearest open bracket that is no block without braces.
    fn bracket(&self) -> Option<usize> {
        self.frames.iter().rposition(|frame| !frame.implicit())
    }

    /// The open bracket that the text at `start` closes.
    fn closed(&self, src: &[u8], start: usize) -> Option<usize> {
        if !matches!(at(src, start), b')' | b']' | b'}' | b'|' | b'#') {
            return None;
        }
        let rest = &src[start.min(src.len())..];
        let nearest = self.bracket()?;
        if rest.starts_with(self.frames[nearest].closer) {
            return Some(nearest);
        }
        // One that something else was left open in.
        let from = self.frames.len().saturating_sub(64);
        let closes = |frame: &Frame| frame.closer.len() == 1 && rest.starts_with(frame.closer);
        self.frames[from..].iter().rposition(closes).map(|found| from + found)
    }

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let one = start + 1;
        if let Some(found) = self.closed(src, start) {
            let frame = &self.frames[found];
            return (Class::Close(frame.bracket), start + frame.closer.len());
        }
        match at(src, start) {
            b'(' | b'[' | b'{' => self.open(src, start),
            b',' => (Class::Comma, one),
            b';' => (Class::Semicolon, one),
            b'"' => {
                let (end, closed) = string_end(src, start);
                (if closed { Class::Constant } else { Class::Broken }, end)
            }
            // `'name` is the name of a name.
            b'\'' => character_end(src, start).map_or((Class::Prefix, one), |end| (Class::Constant, end)),
            b'`' => quoted_end(src, start).map_or((Class::Broken, one), |end| (Class::Operator, end)),
            b'0'..=b'9' => (Class::Constant, number_end(src, start)),
            _ if starts_word(src, start) => self.word(src, start),
            _ if is_symbol(src, start) => self.operator(src, start),
            _ => (Class::Other, character(src, start).1),
        }
    }

    fn open(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let one = start + 1;
        let mut end = one;
        let (bracket, closer): (Bracket, &'static [u8]) = match at(src, start) {
            b'(' if self.extensions.unboxed && at(src, one) == b'#' && !is_symbol(src, start + 2) => {
                end = start + 2;
                (Bracket::Group, b"#)")
            }
            b'(' => (Bracket::Group, b")"),
            b'{' if self.braced.is_some() => (Bracket::Block, b"}"),
            b'{' => (Bracket::Record, b"}"),
            _ if src[one..].starts_with(b"||") => {
                end = start + 3;
                (Bracket::Quote, b"||]")
            }
            _ if at(src, one) == b'|' => {
                end = start + 2;
                (Bracket::Quote, b"|]")
            }
            _ => {
                let word = word_end(src, one);
                if self.extensions.quotes && at(src, word) == b'|' && word > one {
                    match &src[one..word] {
                        b"e" | b"p" | b"t" => return self.push(Bracket::Quote, Mode::Inside, b"|]", word + 1),
                        b"d" => {
                            self.opening = Some(Mode::Where);
                            return self.push(Bracket::Quote, Mode::Inside, b"|]", word + 1);
                        }
                        _ => {
                            if let Some(length) = src[word..].windows(2).position(|text| text == b"|]") {
                                return (Class::Constant, word + length + 2);
                            }
                            // No other one closes either.
                            self.extensions.quotes = false;
                        }
                    }
                }
                (Bracket::List, b"]")
            }
        };
        let mode = self.braced.take().unwrap_or(Mode::Inside);
        self.header &= bracket != Bracket::Block;
        self.push(bracket, mode, closer, end)
    }

    fn push(&mut self, bracket: Bracket, mode: Mode, closer: &'static [u8], end: usize) -> (Class, usize) {
        self.frames.push(Frame::new(bracket, mode, 0, closer));
        (Class::Open(bracket), end)
    }

    fn word(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let mut end = word_end(src, start);
        if starts_constructor(src, start) {
            // `Data.Map.insert`, `Map.!`
            while at(src, end) == b'.' {
                if starts_word(src, end + 1) {
                    let part = end + 1;
                    end = word_end(src, part);
                    if !starts_constructor(src, part) {
                        let class = if self.opens(&src[part..end]) == Some(Mode::Do) { Class::Keyword } else { Class::Name };
                        return (class, end);
                    }
                } else if is_symbol(src, end + 1) {
                    return (Class::Operator, operator_end(src, end + 1));
                } else {
                    break;
                }
            }
            return (Class::Constructor, end);
        }
        let word = &src[start..end];
        let (begins, header, after) = (self.top().start, self.header, self.after(src, end));
        let declares = begins && matches!(self.top().mode, Mode::File | Mode::Where | Mode::Let);
        let class = match word {
            b"_" => Class::Constant,
            b"case" | b"class" | b"data" | b"deriving" | b"do" | b"else" | b"if" | b"import" | b"in" | b"infix" | b"infixl"
            | b"infixr" | b"instance" | b"let" | b"module" | b"newtype" | b"of" | b"then" | b"type" | b"where" => Class::Keyword,
            b"forall" if starts_word(src, after) || matches!(at(src, after), b'(' | b'{') => Class::Keyword,
            b"mdo" | b"rec" if self.extensions.recursive => Class::Keyword,
            b"proc" if self.extensions.arrows => Class::Keyword,
            b"cases" if self.lambda => Class::Keyword,
            b"default" if declares && !matches!(at(src, after), b'=' | b':') => Class::Keyword,
            b"foreign" if declares && (src[after..].starts_with(b"import") || src[after..].starts_with(b"export")) => Class::Keyword,
            b"pattern" if (header || declares) && self.names_pattern(src, after) => Class::Keyword,
            b"as" | b"hiding" | b"qualified" | b"safe" if header && self.top().mode == Mode::File => Class::Keyword,
            _ => Class::Name,
        };
        (class, end)
    }

    /// True if `pattern` declares or names the one that comes after it.
    fn names_pattern(&self, src: &[u8], after: usize) -> bool {
        starts_constructor(src, after) || self.header && at(src, after) == b'(' || {
            // `pattern x :> y = ...`
            let second = self.after(src, word_end(src, after));
            starts_word(src, after) && matches!(at(src, second), b':' | b'`') && at(src, second + 1) != b':'
        }
    }

    /// Where the token after `end` starts, on the same line.
    fn after(&self, src: &[u8], end: usize) -> usize {
        end + src[end..].iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count()
    }

    fn operator(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let mut end = operator_end(src, start);
        // `|]`, `#)` right after an operator.
        if let Some(closer) = self.bracket().map(|found| self.frames[found].closer).filter(|closer| closer.len() > 1) {
            let run = closer.len() - 1;
            if end - start > run && src[end - run..].starts_with(closer) {
                end -= run;
            }
        }
        let tight = self.operand && !self.spaced;
        let touches = !matches!(at(src, end), b' ' | b'\t' | b'\n' | b'\r' | b')' | b',' | b']' | 0);
        let class = match &src[start..end] {
            b"=" => Class::Equals,
            b"|" => Class::Bar,
            b"->" | b"\xe2\x86\x92" => Class::Arrow,
            b"<-" | b"\xe2\x86\x90" => Class::LeftArrow,
            b"=>" | b"\xe2\x87\x92" => Class::DoubleArrow,
            b"::" | b"\xe2\x88\xb7" => Class::Colons,
            b"\\" => Class::Lambda,
            b".." => Class::Dots,
            b"\xe2\x88\x80" => Class::Keyword,
            b"@" if !tight && touches => Class::TypeAt,
            b"@" => Class::As,
            b"!" | b"~" if !tight && touches => Class::Prefix,
            b"$" | b"$$" if self.extensions.splices && !tight && touches => Class::Prefix,
            b"?" if !tight && starts_word(src, end) => Class::Prefix,
            b"#" if self.extensions.labels && !tight && starts_word(src, end) => return (Class::Constant, word_end(src, end)),
            _ => Class::Operator,
        };
        (class, end)
    }

    /// The block that a word opens.
    fn opens(&self, word: &[u8]) -> Option<Mode> {
        match word {
            b"where" => Some(Mode::Where),
            b"let" => Some(Mode::Let),
            b"do" => Some(Mode::Do),
            b"mdo" | b"rec" if self.extensions.recursive => Some(Mode::Do),
            b"of" => Some(Mode::Of),
            b"case" | b"cases" if self.lambda => Some(Mode::Of),
            _ => None,
        }
    }

    /// What the token changes about what is open.
    fn follow(&mut self, class: Class, text: &[u8]) {
        let begins = std::mem::replace(&mut self.top().start, false);
        match class {
            Class::Keyword => {
                let word = text.rsplit(|byte| *byte == b'.').next().unwrap_or(text);
                self.opening = self.opens(word);
                let lambda = self.lambda;
                let top = self.top();
                match word {
                    b"if" => top.ifs += 1,
                    b"else" => top.ifs = top.ifs.saturating_sub(1),
                    b"case" if !lambda => top.cases += 1,
                    b"of" => top.cases = top.cases.saturating_sub(1),
                    b"module" | b"import" if begins && top.mode == Mode::File => self.header = true,
                    _ => {}
                }
            }
            Class::Close(_) => {
                if let Some(found) = self.bracket() {
                    self.released = self.frames[found].mode == Mode::Let;
                    self.frames.truncate(found.max(1));
                }
            }
            Class::Semicolon => self.line(),
            Class::Lambda => self.top().lambdas += 1,
            Class::Bar => (self.top().guard, self.top().typing) = (true, false),
            Class::Equals => (self.top().guard, self.top().bound, self.top().typing) = (false, true, false),
            Class::Arrow if self.top().lambdas > 0 => self.top().lambdas -= 1,
            Class::Arrow if !self.top().typing => (self.top().guard, self.top().bound) = (false, true),
            Class::Colons => self.top().typing = true,
            Class::Comma | Class::LeftArrow => self.top().typing = false,
            _ => {}
        }
        self.lambda = class == Class::Lambda;
        self.operand = matches!(class, Class::Name | Class::Constructor | Class::Constant | Class::Close(_));
        self.last = class;
    }

    fn line(&mut self) {
        self.top().begin();
        if self.top().mode == Mode::File {
            self.header = false;
        }
    }

    /// Closes the innermost block.
    fn shut(&mut self) {
        if self.top().implicit() && self.frames.len() > 1 {
            self.released = self.top().mode == Mode::Let;
            self.queue.push_back(Class::Close(Bracket::Block));
        }
        if self.frames.len() > 1 {
            self.frames.pop();
        }
    }

    fn upcoming(&self, src: &[u8], end: usize) -> Next {
        let mut next = Next { start: end, column: self.column, fresh: false };
        while let Some((end, _)) = trivia_end(src, next.start, self.style) {
            next.fresh |= src[next.start..end].contains(&b'\n');
            next.column = column_after(next.column, &src[next.start..end]);
            next.start = end;
        }
        next
    }

    /// Opens, closes and goes on with blocks before the token after `end`.
    fn settle(&mut self, src: &[u8], end: usize) {
        if !matches!(self.last, Class::Close(_)) {
            self.released = false;
        }
        let next = self.upcoming(src, end);
        let over = next.start >= src.len();
        let guards = self.top().ifs > 0 && at(src, next.start) == b'|' && src[..end].ends_with(b"if");
        if guards && self.last == Class::Keyword && !is_symbol(src, next.start + 1) {
            self.top().ifs -= 1;
            self.opening = Some(Mode::Guards);
        }
        let mut opened = false;
        if let Some(mode) = self.opening.take() {
            let file = mode == Mode::Where && self.header && self.frames.len() == 1;
            if at(src, next.start) == b'{' {
                self.braced = Some(if file { Mode::File } else { mode });
                return;
            }
            if file {
                self.top().column = if over { 1 } else { next.column };
                self.queue.push_back(Class::Semicolon);
                return self.line();
            }
            opened = self.enter(mode, &next, over);
        }
        if over {
            while self.frames.len() > 1 {
                self.shut();
            }
            return;
        }
        if next.fresh && !opened {
            self.lines(src, &next);
        }
        self.interrupted(src, next.start);
    }

    fn enter(&mut self, mode: Mode, next: &Next, over: bool) -> bool {
        self.queue.push_back(Class::Open(Bracket::Block));
        let around = self.frames.iter().rfind(|frame| frame.bracket == Bracket::Block);
        let (column, within) = around.map_or((0, Mode::File), |frame| (frame.column, frame.mode));
        // A `do` in a `do` may go on in the same column.
        let level = mode == Mode::Do && matches!(within, Mode::Do | Mode::Of) && next.column == column && next.fresh;
        let opened = !over && (next.column > column || level) && self.frames.len() < MAX_FRAMES;
        match opened {
            true => self.frames.push(Frame::new(Bracket::Block, mode, next.column, b"")),
            false => {
                self.queue.push_back(Class::Close(Bracket::Block));
                self.released = mode == Mode::Let;
            }
        }
        opened
    }

    /// The next token is the first of its line.
    fn lines(&mut self, src: &[u8], next: &Next) {
        let joins = self.joins(src, next.start);
        let base = self.frames[0].column;
        // Nothing but the file goes on there: a bracket has been left open.
        let braces = self.frames.iter().any(|frame| frame.bracket == Bracket::Block && !frame.implicit());
        if next.column <= base && !joins && !braces && !self.header && self.closed(src, next.start).is_none() {
            while self.frames.len() > 1 {
                self.shut();
            }
        }
        while self.top().implicit() && self.frames.len() > 1 && next.column < self.top().column {
            self.shut();
        }
        while self.top().implicit() && next.column <= self.top().column {
            let word = word_at(src, next.start);
            let alone = self.frames.len() == 1;
            let top = self.top();
            let goes_on = match word {
                b"then" | b"else" => top.ifs > 0,
                b"of" => top.cases > 0,
                b"in" => true,
                b"where" => false,
                _ => !joins && top.mode != Mode::Guards,
            };
            if goes_on || alone {
                if !joins && !matches!(word, b"then" | b"else" | b"of" | b"in" | b"where") {
                    self.queue.push_back(Class::Semicolon);
                    self.line();
                }
                return;
            }
            if top.mode == Mode::Guards && at(src, next.start) == b'|' {
                return;
            }
            self.shut();
        }
    }

    /// True for a token that no line starts with.
    fn joins(&self, src: &[u8], start: usize) -> bool {
        if at(src, start) == b'`' || matches!(at(src, start), b',' | b')' | b']' | b'}') {
            return true;
        }
        let end = operator_end(src, start);
        let spaced = matches!(at(src, end), b' ' | b'\t' | b'\n' | b'\r');
        end > start
            && match &src[start..end] {
                b"\\" | b"-" | b"@" => false,
                b"!" | b"~" | b"$" | b"$$" | b"?" | b"#" => spaced,
                _ => true,
            }
    }

    /// Closes the blocks that the token at `start` cannot go on with.
    fn interrupted(&mut self, src: &[u8], start: usize) {
        if let Some(found) = self.closed(src, start) {
            while self.frames.len() > found + 1 {
                self.shut();
            }
            return;
        }
        if at(src, start) == b',' {
            return self.separated();
        }
        let word = word_at(src, start);
        match word {
            b"then" | b"else" => self.until(|frame| frame.ifs > 0),
            b"of" => self.until(|frame| frame.cases > 0),
            b"in" if !self.released => {
                self.until(|frame| frame.mode == Mode::Let);
                if self.top().mode == Mode::Let && self.top().implicit() {
                    self.shut();
                }
            }
            b"where" => {
                while self.top().implicit() && matches!(self.top().mode, Mode::Do | Mode::Guards) {
                    self.shut();
                }
            }
            b"" if is_symbol(src, start) => match &src[start..operator_end(src, start)] {
                b"=" => self.assigned(),
                b"->" => self.arrived(),
                _ => {}
            },
            _ => {}
        }
    }

    /// Closes the blocks above the nearest one that `wanted` holds for, if no
    /// bracket stands between.
    fn until(&mut self, wanted: impl Fn(&Frame) -> bool) {
        let around = self.bracket().unwrap_or(0);
        let from = around.max(self.frames.len().saturating_sub(64));
        if let Some(found) = self.frames[from..].iter().rposition(wanted) {
            while self.frames.len() > from + found + 1 {
                self.shut();
            }
        }
    }

    /// Before a `,`: it belongs to a bracket, a guard or the names of a type.
    fn separated(&mut self) {
        let outer = self.frames.iter().rposition(|frame| !frame.implicit() || frame.guard);
        let Some(outer) = outer else { return };
        while self.frames.len() > outer + 1 {
            let top = self.top();
            if matches!(top.mode, Mode::Let | Mode::Where) && !top.bound {
                return;
            }
            self.shut();
        }
    }

    /// Before a `=`: no line of a `do` or an `of` has one.
    fn assigned(&mut self) {
        while self.frames.len() > 1 && self.top().implicit() {
            let guarded = self.frames[self.frames.len() - 2].guard;
            let top = self.top();
            let ends = match top.mode {
                Mode::Do | Mode::Of | Mode::Guards => true,
                Mode::Let => top.bound && guarded,
                _ => false,
            };
            if !ends {
                return;
            }
            self.shut();
        }
    }

    /// Before a `->`: a `let` in the guard of an alternative ends.
    fn arrived(&mut self) {
        while self.frames.len() > 1 && self.top().implicit() {
            let guarded = self.frames[self.frames.len() - 2].guard;
            let top = self.top();
            if !(guarded && top.mode == Mode::Let && top.bound && top.lambdas == 0 && !top.typing) {
                return;
            }
            self.shut();
        }
    }
}

#[cfg(test)]
mod reset_tests {
    use super::*;

    fn lex_all(cutter: &mut Cutter, src: &[u8]) -> Vec<(Class, usize, usize)> {
        let mut out = Vec::new();
        let mut start = 0;
        while start < src.len() || cutter.owes() > 0 {
            let (class, end) = cutter.next(src, start);
            out.push((class, start, end));
            start = end;
        }
        out
    }

    #[test]
    fn reset_matches_default_cutter() {
        let first = b"{-# LANGUAGE TemplateHaskell, Arrows #-}\nmodule A where\nf x = do\n  let y = x { a = 1 }\n  case y of\n    Just z -> z\n";
        let second = b"module B where\ndata R = R { rVal :: Int }\ng r = rVal r\n";
        let mut reused = Cutter::default();
        let _ = lex_all(&mut reused, first);
        reused.reset();
        let mut fresh = Cutter::default();
        assert_eq!(lex_all(&mut reused, second), lex_all(&mut fresh, second));
    }
}
