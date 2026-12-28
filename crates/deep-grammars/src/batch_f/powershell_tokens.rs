//! The tokens of PowerShell, for both of its readers. Std only.
//!
//! The same letters are different things in different places: `-f` is an
//! operator after a value and a parameter after the name of a command, `a.b` is
//! a member in one and a file in the other. So the cutter follows what may stand
//! where it is. It knows no more of a statement than that.
//!
//! A word with code in it is cut like a string: `a$b\c` is a word, a reference
//! and a piece. What touches the thing before it has a class of its own.

use super::powershell_scan::{Quoted, Scanner, Square};

/// How deep the code of strings is read.
const MAX_NESTED: u32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Paren,
    /// `$(`, and one in a string or a word.
    Code,
    Splice,
    /// `@(`
    List,
    Block,
    /// The block a method is given: `$a.Where{ ... }`.
    Given,
    /// What `switch` chooses from.
    Switch,
    /// `@{`
    Table,
    Index,
    /// The arguments of a method, and the parameters of a function.
    Call,
    Params,
    /// `[A(...)]`
    Mark,
    /// The head of `foreach`.
    Each,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// The end of a statement.
    End,
    Keyword,
    Label,
    /// The name of a command, and a word it is given.
    Command,
    Word,
    /// The name of a member, a key, a function or a class.
    Name,
    /// `static` and `hidden`
    Modifier,
    Parameter,
    Number,
    /// A string without code in it.
    Text,
    /// A string that never closes.
    Broken,
    /// The quotes of a string with code, and those of one in a word.
    Quote,
    Unquote,
    QuoteIn,
    UnquoteIn,
    /// Text and a variable in a string or a word.
    Piece,
    Reference,
    Variable,
    Splat,
    Type,
    /// An operator before a value, one between two, and `++` after one.
    Prefix,
    Operator,
    Step,
    Assign,
    /// The `,` of a list, and the one between arguments.
    Comma,
    Separator,
    Pipe,
    /// `&&` and `||`
    Chain,
    /// The `&` and the `.` that run something.
    Invoke,
    /// `.`, `::` and `?.`
    Dot,
    Colon,
    /// `>`, and `2>&1` which has no target.
    Redirect,
    Rejoin,
    Open(Bracket),
    Close(Bracket),
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What may stand at a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// A statement, or what follows a `|`, which is no keyword.
    Begin,
    Piped,
    Value,
    /// A value stands there. An operator may follow.
    After,
    /// The words after a command or a keyword.
    Argument,
    /// The name of a function.
    Naming,
    /// The name after a `.`
    Named,
    Key,
    Member,
}

/// The keyword whose block has not come yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Head {
    Plain,
    Do,
    /// The test after a `do` block.
    Until,
    Each,
    For,
    Switch,
    Catch,
    Routine,
    /// The arguments for the constructor of the base: `: base($a)`.
    Based,
    Param,
    Class,
}

/// What a bracket holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    Items,
    For,
    Each,
    Values,
    Mark,
    Table,
    Switch,
    Class,
}

/// What stands after a bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    After,
    Argument,
    /// The next statement of what is around it.
    Start,
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    bracket: Bracket,
    body: Body,
    next: Next,
    head: Option<Head>,
    /// It is the name of a member: `$a.(b)`.
    member: bool,
}

struct Cutter<'a> {
    scan: Scanner<'a>,
    out: Vec<Token>,
    at: usize,
    depth: u32,
    mode: Mode,
    /// Where a name after a `.` goes back to.
    back: Mode,
    head: Option<Head>,
    frames: Vec<Frame>,
    last: Class,
    /// Nothing stands between the last token and this one.
    touching: bool,
    /// The statement has not started yet.
    fresh: bool,
    /// The last word is text. What touches it is no member of it.
    glued: bool,
    /// The last thing is the name of a member.
    member: bool,
    /// The last thing is the block of a `do`.
    looped: bool,
}

fn lower(word: &[u8]) -> Vec<u8> {
    word.to_ascii_lowercase()
}

/// True for the operators that are words: `-eq`, `-cnotlike`.
fn is_operator(name: &[u8]) -> bool {
    let name = lower(name);
    let plain = match name.strip_prefix(b"c").or_else(|| name.strip_prefix(b"i")) {
        Some(rest) if is_compared(rest) => rest,
        _ => &name[..],
    };
    is_compared(plain)
        || matches!(
            plain,
            b"and" | b"or" | b"xor" | b"band" | b"bor" | b"bxor" | b"shl" | b"shr" | b"is" | b"isnot" | b"as" | b"join" | b"f"
        )
}

fn is_compared(name: &[u8]) -> bool {
    matches!(
        name,
        b"eq" | b"ne" | b"gt" | b"ge" | b"lt" | b"le" | b"like" | b"notlike" | b"match" | b"notmatch" | b"contains" | b"notcontains"
            | b"in" | b"notin" | b"replace" | b"split"
    )
}

/// True for the operators that are words and stand before a value.
fn is_prefix(name: &[u8]) -> bool {
    matches!(&lower(name)[..], b"not" | b"bnot" | b"join" | b"split" | b"csplit" | b"isplit")
}

pub fn cut(src: &[u8]) -> Vec<Token> {
    let mut out = Vec::with_capacity(src.len() / 4 + 1);
    cut_from(src, 0, 0, &mut out);
    out
}

fn cut_from(src: &[u8], at: usize, depth: u32, out: &mut Vec<Token>) {
    let mut cutter = Cutter {
        scan: Scanner::new(src),
        out: std::mem::take(out),
        at,
        depth,
        mode: Mode::Begin,
        back: Mode::After,
        head: None,
        frames: Vec::new(),
        last: Class::End,
        touching: false,
        fresh: true,
        glued: false,
        member: false,
        looped: false,
    };
    while cutter.at < src.len() {
        let at = cutter.at;
        cutter.step();
        if cutter.at == at && cutter.mode != Mode::Named {
            let end = cutter.scan.letter(at);
            cutter.push(Class::Unknown, end);
        }
    }
    *out = cutter.out;
}

impl Cutter<'_> {
    fn byte(&self, ahead: usize) -> u8 {
        self.scan.byte(self.at + ahead)
    }

    fn push(&mut self, class: Class, end: usize) {
        self.out.push(Token { class, start: self.at, end });
        self.at = end;
        self.last = class;
        self.touching = true;
        self.fresh = false;
        self.member = false;
        self.looped = false;
        self.glued = matches!(
            class,
            Class::Command | Class::Word | Class::Parameter | Class::Piece | Class::Reference | Class::UnquoteIn | Class::Close(Bracket::Splice)
        );
    }

    fn gap(&mut self, class: Class, end: usize) {
        self.out.push(Token { class, start: self.at, end });
        self.at = end;
        self.touching = false;
    }

    /// Takes a value that ends at `end`.
    fn valued(&mut self, class: Class, end: usize) {
        self.push(class, end);
        self.mode = if self.mode == Mode::Argument { Mode::Argument } else { Mode::After };
    }

    fn body(&self) -> Body {
        self.frames.last().map_or(Body::Items, |frame| frame.body)
    }

    /// What stands at the start of what the innermost bracket holds.
    fn start(&mut self) {
        self.mode = match self.body() {
            Body::Items | Body::For => Mode::Begin,
            Body::Each | Body::Values | Body::Mark => Mode::Value,
            Body::Table => Mode::Key,
            Body::Switch => Mode::Argument,
            Body::Class => Mode::Member,
        };
        self.head = None;
        self.fresh = true;
    }

    fn open(&mut self, bracket: Bracket, length: usize, body: Body, next: Next) {
        self.frames.push(Frame { bracket, body, next, head: self.head, member: self.last == Class::Dot });
        self.push(Class::Open(bracket), self.at + length);
        self.start();
    }

    /// Opens a bracket that is a value.
    fn open_value(&mut self, bracket: Bracket, length: usize, body: Body) {
        let next = if self.mode == Mode::Argument { Next::Argument } else { Next::After };
        self.open(bracket, length, body, next);
    }

    fn close(&mut self, byte: u8) {
        let closes = |bracket: Bracket| match bracket {
            Bracket::Block | Bracket::Given | Bracket::Switch | Bracket::Table => b'}',
            Bracket::Index | Bracket::Mark => b']',
            _ => b')',
        };
        let Some(at) = self.frames.iter().rposition(|frame| closes(frame.bracket) == byte) else {
            return self.push(Class::Unknown, self.at + 1);
        };
        let frame = self.frames[at];
        self.frames.truncate(at);
        self.push(Class::Close(frame.bracket), self.at + 1);
        (self.head, self.member) = (frame.head, frame.member);
        match frame.next {
            Next::After => (self.mode, self.head) = (Mode::After, None),
            Next::Argument => self.mode = Mode::Argument,
            Next::Start => {
                self.looped = frame.head == Some(Head::Do);
                self.start();
            }
        }
    }

    fn step(&mut self) {
        let blank = self.scan.blank(self.at);
        if blank > self.at {
            return self.gap(Class::Blank, blank);
        }
        if let Some(end) = self.scan.comment(self.at).filter(|_| self.byte(0) == b'<' || !self.is_glue()) {
            return self.gap(Class::Comment, end);
        }
        match self.byte(0) {
            b'\n' => return self.newline(),
            b';' => {
                self.push(Class::End, self.at + 1);
                return self.start();
            }
            byte @ (b')' | b'}') => return self.close(byte),
            b']' if self.mode != Mode::Argument => return self.close(b']'),
            _ => {}
        }
        match self.mode {
            Mode::Begin | Mode::Piped => self.begin(),
            Mode::Value => self.wanted(),
            Mode::After => {
                if !self.after() {
                    self.wanted();
                }
            }
            Mode::Argument => self.argument(),
            Mode::Naming => {
                let mut end = self.at;
                while end < self.scan.src.len() && !self.scan.byte(end).is_ascii_whitespace() && !matches!(self.scan.byte(end), b'(' | b'{') {
                    end = if self.scan.byte(end) == b'`' { self.scan.escape(end) } else { self.scan.letter(end) };
                }
                if end > self.at {
                    self.push(Class::Name, end);
                }
                self.mode = Mode::Argument;
                if end == self.at {
                    self.argument();
                }
            }
            Mode::Named => self.named(),
            Mode::Key => {
                // `a = if (b) { c } else { d }`
                let goes_on = self.last == Class::Close(Bracket::Block) && self.keyword();
                if !goes_on && !self.value() {
                    let word = self.scan.word(self.at);
                    let end = (self.at..word).find(|at| self.scan.byte(*at) == b'=').unwrap_or(word);
