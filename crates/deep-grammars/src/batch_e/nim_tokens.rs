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

use super::nim_scan::{
    at, blanks_end, character_end, comment_end, gap, is_blank, is_operator, is_word, level, number_end, operator_end, quoted_end,
    starts_word, string_end, word_end, word_level, Level,
};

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
    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if self.closes > 0 {
            self.closes -= 1;
            self.last = Class::Close(Bracket::Block);
            return (self.last, start);
        }
        if let Some(class) = self.then.take() {
            self.last = class;
            return (class, start);
        }
        let (class, end) = self.cut(src, start);
        if !matches!(class, Class::Blank | Class::Comment) {
            self.follow(class, &src[start..end]);
            (self.last, self.fresh) = (class, false);
            self.settle(src, end);
        }
        self.spaced = matches!(class, Class::Blank | Class::Comment | Class::Argument | Class::Single);
        (class, end)
    }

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

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let one = start + 1;
        match at(src, start) {
            0xef if start == 0 && src.starts_with(b"\xef\xbb\xbf") => (Class::Blank, 3),
            byte if is_blank(byte) => {
                let end = blanks_end(src, start);
                let class = match self.takes(src, start, end) {
                    false => Class::Blank,
                    true if self.top().head => Class::Argument,
                    true => Class::Single,
                };
                (class, end)
            }
            b'#' => (Class::Comment, comment_end(src, start)),
            b'"' if self.last == Class::Name && !self.spaced => text(src, start, Class::Raw),
            b'"' => text(src, start, Class::Text),
            b'\'' => character_end(src, start).map_or((Class::Broken, one), |end| (Class::Constant, end)),
            b'`' => quoted_end(src, start).map_or((Class::Broken, one), |end| (Class::Name, end)),
            b'0'..=b'9' => (Class::Constant, number_end(src, start)),
            byte if starts_word(byte) => self.word(src, start),
            b'(' | b'[' | b'{' => self.open(src, start),
            b')' | b']' | b'}' => self.close(src, start),
            b'.' if at(src, one) == b'}' => self.close(src, start),
            b',' => (self.comma(), one),
            b';' if self.top().bracket != Bracket::Block => (Class::Semicolon, one),
            b';' if self.top().inline => (Class::Also, one),
            b';' => (Class::Newline, one),
            // `{:}` is an empty table.
            b':' if self.last == Class::Open(Bracket::Table) && at(src, gap(src, one).next) == b'}' => (Class::Constant, one),
            b':' if at(src, one) == b':' => (Class::Infix(Level::Other), start + 2),
            b':' => (self.colon(), one),
            byte if is_operator(byte) => self.operator(src, start),
            _ => (Class::Other, one),
        }
    }

    /// True for the space after which the arguments of a call begin.
    fn takes(&mut self, src: &[u8], start: usize, end: usize) -> bool {
        self.callable
            && !self.top().naming
            && !src[start..end].contains(&b'\n')
            && !self.frames.iter().any(|frame| frame.bracket == Bracket::Pragma)
            && begins(src, end)
    }

    fn word(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = word_end(src, start);
        let word = &src[start..end];
        if at(src, end) == b'"' && matches!(word, b"r" | b"R") {
            return (Class::Text, string_end(src, end, true).0);
        }
        if self.last == Class::Dot {
            return (Class::Name, end);
        }
        let next = gap(src, end).next;
        let start = self.top().start;
        let block = self.top().bracket == Bracket::Block;
        let class = match word {
            b"nil" => Class::Constant,
            b"in" if self.top().waiting.last() == Some(&Wait::For) => Class::Keyword,
            b"from" if start => Class::Keyword,
            b"of" if self.top().heading == Some(Mode::Fields) && !self.fresh => Class::Inherit,
            b"of" if self.fresh || self.top().waiting.last() == Some(&Wait::Case) => Class::Keyword,
            b"type" if start && block && end != next => Class::Keyword,
            b"var" if start && (block || self.top().bracket == Bracket::Group) => Class::Keyword,
            b"static" if start && at(src, next) == b':' => Class::Keyword,
            b"not" => Class::Prefix,
            b"ref" | b"ptr" | b"var" | b"distinct" | b"static" | b"type" | b"addr" if begins(src, next) => Class::Prefix,
            b"ref" | b"ptr" | b"var" | b"distinct" | b"static" | b"type" | b"addr" => Class::Constant,
            _ => match word_level(word) {
                Some(level) => Class::Infix(level),
                None if is_keyword(word) => Class::Keyword,
                None => Class::Name,
            },
        };
        (class, end)
    }

    fn operator(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = operator_end(src, start);
        let class = match &src[start..end] {
            b"." => Class::Dot,
            b"=" => self.equals(),
            b"*" if self.operand && self.top().naming => Class::Export,
            _ if !self.operand => Class::Prefix,
            op => Class::Infix(level(op)),
        };
        (class, end)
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

    fn open(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let touches = self.operand && !self.spaced;
        let header = matches!(self.top().waiting.last(), Some(Wait::Routine { returns: false, .. }));
        let two = at(src, start + 1);
        let (bracket, end) = match at(src, start) {
            b'(' if header || self.last == Class::Keyword && self.top().head => (Bracket::Params, start + 1),
            b'(' => (if touches { Bracket::Call } else { Bracket::Group }, start + 1),
            b'[' if self.operand => (Bracket::Index, start + 1 + usize::from(two == b':')),
            b'[' => (Bracket::Array, start + 1),
            _ if two == b'.' && at(src, start + 2) != b'.' => (Bracket::Pragma, start + 2),
            _ => (if touches { Bracket::Lookup } else { Bracket::Table }, start + 1),
        };
        (Class::Open(bracket), end)
    }

    fn close(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = start + 1 + usize::from(at(src, start) == b'.');
        match self.closed(src, start) {
            Some(open) => {
                let bracket = self.frames[open].bracket;
                self.frames.truncate(open);
                (Class::Close(bracket), end)
            }
            None => (Class::Other, end),
        }
    }

    /// What the token asks of the ones after it.
    fn follow(&mut self, class: Class, word: &[u8]) {
        let top = self.top();
        let block = top.bracket == Bracket::Block;
        top.start = false;
        top.head &= matches!(class, Class::Name | Class::Dot | Class::Raw | Class::Text | Class::Open(_) | Class::Close(_));
        match class {
            Class::Keyword => self.keyword(word),
            Class::Open(bracket) => {
                let within = self.top();
                if bracket == Bracket::Index {
                    within.heading = None;
                }
                let names = bracket == Bracket::Params || bracket == Bracket::Group && within.naming;
                let column = within.column;
                self.frames.push(Frame { names, naming: names, ..Frame::new(bracket, column, Mode::Code) });
            }
            Class::Then => {
                top.naming = top.mode == Mode::Fields;
                (top.start, top.head, top.inline, top.commanded) = (true, block, true, false);
            }
            Class::Do | Class::Body => {
                top.branches |= class == Class::Do;
                (top.start, top.head, top.inline, top.commanded) = (true, true, true, false);
                (top.naming, top.typing) = (false, false);
            }
            Class::Colon => {
                top.naming = false;
                top.typing = matches!(top.bracket, Bracket::Block | Bracket::Params | Bracket::Index) || !top.waiting.is_empty();
            }
            Class::Assign => {
                top.naming = false;
                top.typing = block && top.mode == Mode::Types;
            }
            Class::Argument => top.commanded = true,
            Class::Comma | Class::ListComma | Class::Semicolon => {
                top.typing = false;
                if class != Class::ListComma {
                    (top.naming, top.section) = (top.names, None);
                }
                if class == Class::Semicolon {
                    (top.start, top.commanded) = (true, false);
                }
                while matches!(top.waiting.last(), Some(Wait::Routine { .. })) {
                    top.waiting.pop();
                }
            }
            Class::Also => (top.start, top.head, top.commanded, top.typing) = (true, true, false, false),
            Class::Newline => top.begin(),
            _ => {}
        }
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Raw | Class::Broken | Class::Export | Class::Close(_) => true,
            Class::Keyword => matches!(word, b"object" | b"tuple" | b"enum" | b"concept" | b"cast") || is_routine(word),
            _ => false,
        };
        self.callable = match class {
            Class::Name | Class::Raw => true,
            Class::Close(bracket) => !matches!(bracket, Bracket::Params | Bracket::Pragma | Bracket::Block),
            _ => false,
        };
    }

    fn keyword(&mut self, word: &[u8]) {
        let fresh = self.fresh;
        let top = self.top();
        match word {
            _ if is_routine(word) => {
                top.waiting.push(Wait::Routine { typed: top.typing, returns: false });
                top.naming = true;
            }
            b"case" => {
                top.branches = true;
                top.waiting.push(Wait::Case);
            }
            b"for" => top.waiting.push(Wait::For),
            b"in" => {
                top.waiting.pop();
                top.waiting.push(Wait::Clause);
            }
            b"if" | b"elif" | b"else" | b"when" | b"while" | b"of" | b"try" | b"except" | b"finally" | b"block" | b"defer"
            | b"static" | b"do" => {
                if top.waiting.last() == Some(&Wait::Case) {
                    top.waiting.pop();
                }
                top.waiting.push(Wait::Clause);
                (top.naming, top.branches) = (false, true);
                (top.typing, top.commanded) = (top.typing && !fresh, top.commanded && !fresh);
                // The parameters of a `do` are read like those of a `proc`.
                top.head = word == b"do";
            }
            b"let" | b"var" | b"const" | b"using" | b"type" => {
                let mode = if word == b"type" { Mode::Types } else { Mode::Values };
                (top.mode, top.section, top.naming) = (mode, Some(mode), true);
            }
            b"import" | b"export" => top.branches = true,
            b"object" | b"tuple" | b"enum" => top.heading = Some(Mode::Fields),
            b"concept" => top.heading = Some(Mode::Code),
            _ => {}
        }
    }

    /// Decides what stands between the token that ends at `end` and the next.
    fn settle(&mut self, src: &[u8], end: usize) {
        let gap = gap(src, end);
        self.fresh = gap.breaks;
        if let Some(open) = self.closed(src, gap.next) {
            return self.leave(open);
        }
        let top = self.top();
        let ends = !top.commanded && !top.naming && top.bracket == Bracket::Block && top.section.is_none();
        let waits = top.waiting.iter().any(|wait| !matches!(wait, Wait::Routine { .. }));
        if at(src, gap.next) == b',' && (gap.breaks || ends && !waits) {
            if let Some(open) = self.bracket() {
                return self.leave(open);
            }
        }
        if gap.next >= src.len() {
            self.closes = self.frames.iter().skip(1).filter(|frame| frame.bracket == Bracket::Block).count();
            self.frames.truncate(1);
        } else if gap.breaks {
            self.line(src, gap.next, gap.column);
        } else if matches!(&src[gap.next..word_end(src, gap.next)], b"elif" | b"else" | b"except" | b"finally") {
            // The last line of a block goes on with a clause of what holds it.
            while self.frames.len() > 1 && self.top().bracket == Bracket::Block && !self.top().branches {
                self.frames.pop();
                self.closes += 1;
            }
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

    /// The next token starts a line, `column` far right.
    fn line(&mut self, src: &[u8], next: usize, column: u32) {
        let word = &src[next..word_end(src, next)];
        let clause = matches!(word, b"of" | b"elif" | b"else" | b"except" | b"finally" | b"do");
        let last = self.last;
        let top = self.top();
        let deeper = column > top.column;
        let block = top.bracket == Bracket::Block;
        if deeper && !clause {
            let opens = match last {
                Class::Then if top.typing || top.mode == Mode::Values => Some(Mode::Code),
                Class::Then => Some(top.mode),
                Class::Do | Class::Body => Some(Mode::Code),
                Class::Keyword if top.naming && top.section.is_some() => top.section,
                Class::Infix(_) | Class::Prefix | Class::Dot | Class::ListComma | Class::ArgumentComma | Class::Assign => None,
                _ if block => top.heading.take(),
                _ => None,
            };
            if let Some(mode) = opens {
                self.frames.push(Frame::new(Bracket::Block, column, mode));
                self.then = Some(Class::Open(Bracket::Block));
                (self.operand, self.callable) = (false, false);
                return;
            }
        }
        let goes_on = match last {
            Class::Infix(_) | Class::Prefix | Class::Dot => true,
            Class::ListComma | Class::ArgumentComma => column >= top.column,
            Class::Assign | Class::Colon => deeper,
            _ => false,
        };
        if goes_on {
            return;
        }
        if !block {
            // A bracket that never closes ends where a declaration starts a line.
            let within = matches!(last, Class::Open(_) | Class::Comma | Class::Semicolon | Class::Colon | Class::Assign);
            if within || deeper || !(is_routine(word) || matches!(word, b"type" | b"const" | b"import" | b"let" | b"var")) {
                return;
            }
            while self.top().bracket != Bracket::Block {
                self.frames.pop();
            }
        }
        while self.frames.len() > 1 && self.top().bracket == Bracket::Block && self.top().column > column {
            self.frames.pop();
            self.closes += 1;
        }
        if self.closes > 0 {
            (self.operand, self.callable) = (true, false);
        }
        let closes = self.closes;
        let top = self.top();
        if top.bracket != Bracket::Block {
            return;
        }
        // The first line of the file sets where the others stand.
        top.column = top.column.min(column);
        let dot = at(src, next) == b'.' && !is_operator(at(src, next + 1));
        if clause || dot || column > top.column && closes == 0 {
            return;
        }
        top.begin();
        (self.operand, self.callable) = (false, false);
        self.then = Some(Class::Newline);
    }
}

/// True where the first argument of a call can stand after a space.
fn begins(src: &[u8], start: usize) -> bool {
    match at(src, start) {
        b'"' | b'\'' | b'`' | b'(' | b'[' | b'0'..=b'9' => true,
        b'{' => at(src, start + 1) != b'.',
        byte if starts_word(byte) => {
            let word = &src[start..word_end(src, start)];
            !is_keyword(word) && word_level(word).is_none()
                || is_routine(word)
                || matches!(
                    word,
                    b"not" | b"nil" | b"cast" | b"addr" | b"if" | b"when" | b"case" | b"try" | b"block" | b"var" | b"ref" | b"ptr"
                        | b"type" | b"object" | b"tuple" | b"enum" | b"static" | b"distinct" | b"for"
                )
        }
        byte if is_operator(byte) => {
            let end = operator_end(src, start);
            let op = &src[start..end];
            let sign = matches!(level(op), Level::Plus | Level::Times | Level::Power | Level::Join | Level::Other);
            let next = at(src, end);
            (sign || op == b"!") && (is_word(next) || matches!(next, b'(' | b'[' | b'{' | b'"' | b'\'' | b'`'))
        }
        _ => false,
    }
}

/// A string that closes, or what never does.
fn text(src: &[u8], start: usize, class: Class) -> (Class, usize) {
    let (end, closes) = string_end(src, start, class == Class::Raw);
    (if closes { class } else { Class::Broken }, end)
}

fn is_routine(word: &[u8]) -> bool {
    matches!(word, b"proc" | b"func" | b"method" | b"iterator" | b"template" | b"macro" | b"converter")
}

fn is_keyword(word: &[u8]) -> bool {
    is_routine(word)
        || matches!(
            word,
            b"addr" | b"asm" | b"bind" | b"block" | b"break" | b"case" | b"cast" | b"concept" | b"const" | b"continue" | b"defer"
                | b"discard" | b"distinct" | b"do" | b"elif" | b"else" | b"enum" | b"except" | b"export" | b"finally" | b"for"
                | b"if" | b"import" | b"include" | b"let" | b"mixin" | b"nil" | b"not" | b"object" | b"ptr" | b"raise" | b"ref"
                | b"return" | b"static" | b"try" | b"tuple" | b"type" | b"using" | b"var" | b"when" | b"while" | b"yield"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every token but the trivia; those without bytes have no text.
    fn cut(src: &str) -> Vec<(Class, &str)> {
        let mut cutter = Cutter::default();
        let (mut tokens, mut start) = (Vec::new(), 0);
        while start < src.len() || cutter.owes() > 0 {
            let owed = cutter.owes() > 0;
            let (class, end) = cutter.next(src.as_bytes(), start);
            assert!(owed == (end == start) && end <= src.len(), "a wrong end at {start} in {src:?}");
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
    fn a_block_opens_and_closes_with_its_lines() {
        let nested = "if a:\n  while b:\n    c\n\n  # d\n  e\nf\n";
        assert_eq!(count(nested, Class::Open(Bracket::Block)), 2);
        assert_eq!(count(nested, Class::Close(Bracket::Block)), 2);
        assert_eq!(count(nested, Class::Newline), 2);
        assert_eq!(count("if a:\n  b", Class::Close(Bracket::Block)), 1);
        assert_eq!(count("f(proc () =\n  a\n  b\n)", Class::Open(Bracket::Block)), 1);
    }

    #[test]
    fn a_line_goes_on_in_a_bracket_and_after_an_operator() {
        for src in ["a = f(1,\n2,\n  3)", "a = b +\n  c", "a = b and\n  c", "a = b\n  .c()"] {
            assert_eq!(count(src, Class::Newline) + count(src, Class::Open(Bracket::Block)), 0, "{src:?}");
        }
        assert_eq!(count("a\nb; c", Class::Newline), 2);
    }

    #[test]
    fn a_space_hands_over_arguments() {
        assert_eq!(count("echo a, b\nx.y z\nf -1\ng @[1]\nh \"i\"", Class::Argument), 5);
        assert_eq!(count("echo a, b, c", Class::ArgumentComma), 2);
        assert_eq!(count("a - 1\nb (c) + 1\nd and e\nf = g\nh in i", Class::Argument), 1);
        assert_eq!(count("a = f b\nreturn g c", Class::Single), 2);
        assert_eq!(count("let a {.b c.} = 1", Class::Single), 0);
    }

    #[test]
    fn a_colon_types_a_name_or_opens_a_body() {
        assert_eq!(count("if a: b\nelif c: d\nelse: e\nfor x in y: z\nwhile a: b", Class::Then), 5);
        assert_eq!(count("withLock a: b\nspawn: c", Class::Do), 2);
        assert_eq!(count("var a: int\nproc f(a: int): int\nf(b: 1)\n{c: 2}", Class::Colon), 5);
        assert_eq!(count("type A = object\n  case k: K\n  of b: c: int", Class::Then), 1);
    }

    #[test]
    fn an_equals_sign_opens_a_body_or_gives_a_value() {
        assert_eq!(count("proc f(a = 1): int = a\nfunc g = b", Class::Body), 2);
        assert_eq!(count("proc f(a = 1): int = a\nb = 2\nlet c = 3", Class::Assign), 3);
        assert_eq!(count("type F = proc (a: int): int\nlet g: proc () = h", Class::Assign), 2);
    }

    #[test]
    fn a_star_exports_a_name() {
        assert_eq!(count("proc f*(a: int) = b * c\nlet d*, e* = 1\ntype T*[A] = object\n  x*: A", Class::Export), 5);
    }

    #[test]
    fn a_bracket_is_told_by_what_stands_before_it() {
        for (src, bracket) in [
            ("a = (b)", Bracket::Group),
            ("a(b)", Bracket::Call),
            ("proc a(b: int)", Bracket::Params),
            ("a = proc (b: int)", Bracket::Params),
            ("a = [b]", Bracket::Array),
            ("a[b]", Bracket::Index),
            ("a[:b]", Bracket::Index),
            ("a = {b}", Bracket::Table),
            ("a{b}", Bracket::Lookup),
            ("{.a.}", Bracket::Pragma),
        ] {
            assert_eq!(count(src, Class::Open(bracket)), 1, "{src:?}");
            assert_eq!(count(src, Class::Close(bracket)), 1, "{src:?}");
        }
    }

    #[test]
    fn a_literal_is_one_token() {
        for src in ["1_000.5e-3'f32", "0xFF'u8", "'\\''", "\"a\\\"b\"", "r\"a\\\"", "\"\"\"a\"b\"\"\"", "`a b`"] {
            assert_eq!(cut(src).len(), 1, "{src:?}");
        }
        assert_eq!(cut("1 .. 2").len(), 3);
        assert_eq!(cut("#[ a #[ b ]# c ]#\nd # e").len(), 1);
        assert_eq!(count("a \"b", Class::Broken), 1);
    }

    #[test]
    fn unclosed_and_stray_brackets_reach_the_end() {
        for src in ["f(a", "a)b", "}]", "if a:\n  f(\nb", "{.a", "case", "proc", "\u{e9} = \u{1f600}"] {
            assert!(!cut(src).is_empty(), "{src:?}");
        }
    }
}
