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
    at, character, character_end, column_after, extends, is_symbol, number_end, operator_end, quoted_end, starts_constructor,
    starts_word, string_end, style, trivia_end, word_end, Style,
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
    fn top(&mut self) -> &mut Frame {
        // The block of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    /// The nearest open bracket that is no block without braces.
    fn bracket(&self) -> Option<usize> {
        self.frames.iter().rposition(|frame| !frame.implicit())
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
}
