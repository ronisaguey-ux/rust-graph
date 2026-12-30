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

#[inline]
fn lower_stack<'b, const N: usize>(word: &[u8], buf: &'b mut [u8; N]) -> Option<&'b [u8]> {
    if word.len() > N {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(word) {
        *dst = src.to_ascii_lowercase();
    }
    Some(&buf[..word.len()])
}

/// True for the operators that are words: `-eq`, `-cnotlike`.
fn is_operator(name: &[u8]) -> bool {
    let mut buf = [0u8; 16];
    let Some(name) = lower_stack(name, &mut buf) else { return false };
    let plain = match name.strip_prefix(b"c").or_else(|| name.strip_prefix(b"i")) {
        Some(rest) if is_compared(rest) => rest,
        _ => name,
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
    let mut buf = [0u8; 8];
    let Some(name) = lower_stack(name, &mut buf) else { return false };
    matches!(name, b"not" | b"bnot" | b"join" | b"split" | b"csplit" | b"isplit")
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
                    if end > self.at {
                        self.push(Class::Name, end);
                    }
                    self.mode = Mode::After;
                }
            }
            Mode::Member => self.in_class(),
        }
    }

    fn newline(&mut self) {
        let joined = match self.body() {
            Body::Each | Body::For | Body::Values | Body::Mark => true,
            Body::Switch => !self.fresh,
            Body::Class => matches!(self.last, Class::Type | Class::Modifier),
            Body::Items | Body::Table => false,
        } || self.head.is_some()
            || matches!(
                self.last,
                Class::Operator | Class::Prefix | Class::Assign | Class::Comma | Class::Pipe | Class::Chain | Class::Invoke | Class::Dot
                    | Class::Close(Bracket::Mark)
            );
        let joined = joined || {
            let next = self.scan.next(self.at + 1);
            if self.scan.byte(next) == b'|' || self.scan.starts(next, b"&&") {
                true
            } else if self.last == Class::Close(Bracket::Block) || self.looped {
                let mut buf = [0u8; 8];
                let word = lower_stack(&self.scan.src[next..self.scan.name(next)], &mut buf).unwrap_or(b"");
                (self.last == Class::Close(Bracket::Block) && matches!(word, b"else" | b"elseif" | b"catch" | b"finally"))
                    || (self.looped && matches!(word, b"while" | b"until"))
            } else {
                false
            }
        };
        if joined {
            return self.gap(Class::Blank, self.at + 1);
        }
        self.push(Class::End, self.at + 1);
        self.start();
    }

    /// The keyword at this place, and what stands after it.
    fn keyword(&mut self) -> bool {
        let end = self.scan.name(self.at);
        if matches!(self.scan.byte(end), b'-' | b'.' | b'\\' | b'/' | b':' | b'=') {
            return false;
        }
        let mut buf = [0u8; 16];
        let Some(word) = lower_stack(&self.scan.src[self.at..end], &mut buf) else { return false };
        let next = self.scan.next(end);
        let follows = self.scan.byte(next);
        let named = self.scan.name(self.scan.blank(end)) > self.scan.blank(end);
        let (mode, head) = match word {
            b"while" | b"until" if self.looped && follows == b'(' => (Mode::Argument, Some(Head::Until)),
            b"if" | b"elseif" | b"while" if follows == b'(' => (Mode::Argument, Some(Head::Plain)),
            b"for" if follows == b'(' => (Mode::Argument, Some(Head::For)),
            b"foreach" if matches!(follows, b'(' | b'-') => (Mode::Argument, Some(Head::Each)),
            b"switch" if matches!(follows, b'(' | b'-') => (Mode::Argument, Some(Head::Switch)),
            b"param" if follows == b'(' => (Mode::Argument, Some(Head::Param)),
            b"do" if follows == b'{' => (Mode::Argument, Some(Head::Do)),
            b"else" | b"try" | b"finally" | b"begin" | b"process" | b"end" | b"clean" | b"dynamicparam" if follows == b'{' => {
                (Mode::Argument, Some(Head::Plain))
            }
            b"catch" | b"trap" if matches!(follows, b'{' | b'[') => (Mode::Argument, Some(Head::Catch)),
            b"data" if follows == b'{' || named && matches!(self.scan.byte(self.scan.next(self.scan.name(next))), b'{' | b'-') => {
                (Mode::Argument, Some(Head::Plain))
            }
            b"function" | b"filter" | b"workflow" | b"configuration" if named => (Mode::Naming, Some(Head::Routine)),
            b"class" | b"enum" if named => (Mode::Argument, Some(Head::Class)),
            b"using" if named => (Mode::Argument, None),
            b"return" | b"throw" | b"exit" => (Mode::Begin, None),
            b"break" | b"continue" => (Mode::Argument, None),
            _ => return false,
        };
        self.push(Class::Keyword, end);
        (self.mode, self.head) = (mode, head);
        true
    }

    /// The start of a statement or of a part of a pipeline.
    fn begin(&mut self) {
        let (byte, second) = (self.byte(0), self.byte(1));
        let runs = byte == b'.' && (second.is_ascii_whitespace() || matches!(second, b'$' | b'(' | b'{') || self.scan.quote(self.at + 1).is_some());
        if runs || byte == b'&' && second != b'&' {
            self.push(Class::Invoke, self.at + 1);
            self.mode = Mode::Argument;
            return;
        }
        if byte == b':' && self.scan.name(self.at + 1) > self.at + 1 {
            let end = self.scan.name(self.at + 1);
            return self.push(Class::Label, end);
        }
        if self.mode == Mode::Begin && self.keyword() || self.value() || self.control() {
            return;
        }
        let end = self.scan.word(self.at);
        let sign = self.scan.blank(end);
        if end > self.at && sign > end && self.scan.byte(sign) == b'=' && self.scan.byte(sign + 1) != b'=' {
            self.push(Class::Name, end);
            self.mode = Mode::After;
        } else if end > self.at {
            self.push(Class::Command, end);
            self.mode = Mode::Argument;
        }
    }

    /// A value has to stand here. A word is none, but it is read as one.
    fn wanted(&mut self) {
        if self.value() || self.control() {
            return;
        }
        let (class, end) = match self.body() {
            Body::Mark => (Class::Name, self.scan.type_name(self.at)),
            _ => (Class::Word, self.scan.name(self.at)),
        };
        if end > self.at {
            self.valued(class, end);
        }
    }

    /// A value that is no word.
    fn value(&mut self) -> bool {
        let at = self.at;
        let words = self.mode == Mode::Argument;
        match (self.byte(0), self.byte(1)) {
            (b'$', b'(') => self.open_value(Bracket::Code, 2, Body::Items),
            (b'$', _) => match self.scan.variable(at) {
                Some(end) => self.valued(Class::Variable, end),
                None => return false,
            },
            (b'@', b'(') => self.open_value(Bracket::List, 2, Body::Items),
            (b'@', b'{') => self.open_value(Bracket::Table, 2, Body::Table),
            (b'@', _) => {
                let end = self.scan.name(at + 1);
                match self.scan.here(at) {
                    Some(text) => self.text(text, Class::Quote),
                    None if end > at + 1 => self.valued(Class::Splat, end),
                    None => return false,
                }
            }
            (b'(', _) => self.open_value(Bracket::Paren, 1, Body::Items),
            (b'{', _) => self.open_value(Bracket::Block, 1, Body::Items),
            (b'[', _) if !words => match self.scan.square(at) {
                Square::Type(end) => self.valued(Class::Type, end),
                Square::Mark(_) => self.open(Bracket::Mark, 1, Body::Mark, Next::Start),
                Square::Other => return false,
            },
            _ if self.scan.quote(at).is_some() => match self.scan.string(at) {
                Some(text) => self.text(text, Class::Quote),
                None => {
                    let line = self.scan.src[at..].iter().position(|byte| *byte == b'\n');
                    self.valued(Class::Broken, line.map_or(self.scan.src.len(), |line| at + line));
                }
            },
            _ => {
                if let Some(end) = self.scan.number(at).filter(|end| !words || self.scan.word(at) == *end) {
                    self.valued(Class::Number, end);
                    return true;
                }
                return !words && self.prefix();
            }
        }
        true
    }

    /// An operator before a value.
    fn prefix(&mut self) -> bool {
        let dash = self.scan.dash(self.at);
        let name = self.scan.name(self.at + dash);
        let length = match (self.byte(0), self.byte(1)) {
            (b'+', b'+') | (b'-', b'-') => 2,
            (b'+' | b'!' | b',', _) => 1,
            _ if dash > 0 && is_prefix(&self.scan.src[self.at + dash..name]) => name - self.at,
            _ if dash > 0 => dash,
            _ => return false,
        };
        self.push(Class::Prefix, self.at + length);
        self.mode = Mode::Value;
        true
    }

    /// What ends a part of a pipeline: `|`, `&&`, `&`, `2>&1`.
    fn control(&mut self) -> bool {
        let (byte, second) = (self.byte(0), self.byte(1));
        match (byte, second) {
            (b'|', b'|') | (b'&', b'&') => {
                self.push(Class::Chain, self.at + 2);
                self.mode = Mode::Begin;
            }
            (b'|', _) => {
                self.push(Class::Pipe, self.at + 1);
                self.mode = Mode::Piped;
            }
            (b'&', _) => {
                self.push(Class::End, self.at + 1);
                self.start();
            }
            _ => {
                let stream = usize::from(matches!(byte, b'1'..=b'6' | b'*'));
                if self.byte(stream) != b'>' {
                    return false;
                }
                let length = stream + 1 + usize::from(self.byte(stream + 1) == b'>');
                if self.byte(length) == b'&' && matches!(self.byte(length + 1), b'1' | b'2') {
                    let mode = self.mode;
                    self.push(Class::Rejoin, self.at + length + 2);
                    self.mode = mode;
                } else {
                    self.push(Class::Redirect, self.at + length);
                    self.mode = Mode::Argument;
                }
            }
        }
        true
    }

    /// The `.` before the name of a member.
    fn dot(&mut self) -> bool {
        let length = match (self.byte(0), self.byte(1)) {
            (b':', b':') | (b'?', b'.') => 2,
            (b'.', _) => 1,
            _ => return false,
        };
        let next = if self.mode == Mode::Argument { self.at + length } else { self.scan.next(self.at + length) };
        let named = self.scan.name(next) > next || matches!(self.scan.byte(next), b'$' | b'(' | b'{') || self.scan.quote(next).is_some();
        if named {
            self.back = self.mode;
            self.push(Class::Dot, self.at + length);
            self.mode = Mode::Named;
        }
        named
    }

    /// The name after a `.`: `$a.b`, `$a.$b`, `$a.'b c'`, `$a.(b)`, `$a.{b}`.
    fn named(&mut self) {
        self.mode = self.back;
        let name = self.scan.name(self.at);
        if name > self.at {
            self.push(Class::Name, name);
        } else if !self.value() {
            return;
        }
        self.member = !matches!(self.last, Class::Open(_));
    }

    /// What may follow a value. False if a value stands here instead, as after a
    /// type: `[int] $a`.
    fn after(&mut self) -> bool {
        let typed = self.last == Class::Type;
        let (byte, second) = (self.byte(0), self.byte(1));
        let dash = self.scan.dash(self.at);
        let (class, length) = match (byte, second) {
            (b'.', b'.') => (Class::Operator, 2),
            (b'?', b'?') if self.byte(2) == b'=' => (Class::Assign, 3),
            (b'?', b'?') => (Class::Operator, 2),
            (b'?', b'[') if self.touching => {
                self.open(Bracket::Index, 2, Body::Values, Next::After);
                return true;
            }
            (b'.', _) | (b':', b':') | (b'?', b'.') if self.touching && self.dot() => return true,
            (b'?' | b':', _) => (Class::Operator, 1),
            (b'=', _) => (Class::Assign, 1),
            (b'+' | b'-' | b'*' | b'/' | b'%', b'=') => (Class::Assign, 2),
            (b'+', b'+') | (b'-', b'-') if !typed => {
                self.push(Class::Step, self.at + 2);
                return true;
            }
            (b'*' | b'1'..=b'6', b'>') => return self.control(),
            (b'*' | b'/' | b'%', _) => (Class::Operator, 1),
            (b',', _) if matches!(self.body(), Body::Values | Body::Mark) => (Class::Separator, 1),
            (b',', _) => (Class::Comma, 1),
            (b'[', _) if !typed => {
                self.open(Bracket::Index, 1, Body::Values, Next::After);
                return true;
            }
            (b'(', _) if self.touching && self.is_called() => {
                self.open(Bracket::Call, 1, Body::Values, Next::After);
                return true;
            }
            (b'(', _) if self.last == Class::Name && self.body() == Body::Mark => {
                self.open(Bracket::Call, 1, Body::Mark, Next::After);
                return true;
            }
            (b'{', _) if self.touching && self.member => {
                self.open(Bracket::Given, 1, Body::Items, Next::After);
                return true;
            }
            (b'i' | b'I', b'n' | b'N') if self.body() == Body::Each && self.scan.name(self.at) == self.at + 2 => {
                self.push(Class::Keyword, self.at + 2);
                self.mode = Mode::Begin;
                return true;
            }
            _ if dash > 0 => {
                let name = self.scan.name(self.at + dash);
                match is_operator(&self.scan.src[self.at + dash..name]) {
                    true => (Class::Operator, name - self.at),
                    false if typed => return false,
                    false => (Class::Operator, dash),
                }
            }
            (b'+', _) if !typed => (Class::Operator, 1),
            _ => return self.control(),
        };
        self.push(class, self.at + length);
        self.mode = match (class, self.body()) {
            (Class::Assign, Body::Items | Body::For | Body::Table | Body::Class) => Mode::Begin,
            _ => Mode::Value,
        };
        true
    }

    /// True when a `(` here holds the arguments of what stands before it.
    fn is_called(&self) -> bool {
        self.member || self.last == Class::Close(Bracket::Index)
    }

    /// True when what stands here is a part of the word before it.
    fn is_glue(&self) -> bool {
        self.touching
            && self.mode == Mode::Argument
            && match self.last {
                Class::Parameter => self.scan.byte(self.at - 1) != b':',
                Class::Command | Class::Word | Class::Piece | Class::Reference | Class::Variable | Class::Text | Class::Unquote | Class::UnquoteIn => true,
                Class::Name => self.head.is_none(),
                Class::Close(bracket) => matches!(bracket, Bracket::Splice | Bracket::Code | Bracket::Index | Bracket::Call),
                _ => false,
            }
    }

    /// True when a member of the value before it may stand here.
    fn is_chain(&self) -> bool {
        self.touching
            && !self.glued
            && match self.last {
                Class::Variable | Class::Text | Class::Unquote => true,
                Class::Name => self.head.is_none(),
                Class::Close(bracket) => !matches!(bracket, Bracket::Splice | Bracket::Block | Bracket::Switch | Bracket::Params | Bracket::Each),
                _ => false,
            }
    }

    /// A word after a command or a keyword.
    fn argument(&mut self) {
        let (at, byte) = (self.at, self.byte(0));
        if self.is_chain() {
            let index = match (byte, self.byte(1)) {
                (b'[', _) => 1,
                (b'?', b'[') => 2,
                _ => 0,
            };
            if index > 0 {
                return self.open(Bracket::Index, index, Body::Values, Next::Argument);
            }
            if byte == b'(' && self.is_called() {
                return self.open(Bracket::Call, 1, Body::Values, Next::Argument);
            }
            if self.dot() {
                return;
            }
        }
        if let Some(head) = self.head {
            if self.headed(head) {
                return;
            }
        }
        if byte == b',' {
            return self.push(Class::Comma, at + 1);
        }
        if byte == b'{' && self.body() == Body::Switch && self.head.is_none() && !self.fresh {
            return self.open(Bracket::Block, 1, Body::Items, Next::Start);
        }
        if self.is_glue() {
            return self.glue();
        }
        if self.control() || self.value() {
            return;
        }
        let dash = self.scan.dash(at);
        let letter = self.scan.byte(at + dash);
        if dash > 0 && (letter.is_ascii_alphabetic() || matches!(letter, b'_' | b'?')) {
            let mut end = at + dash;
            while end < self.scan.src.len() && self.scan.word(end) > end && !matches!(self.scan.byte(end), b'.' | b'[' | b':') && self.scan.quote(end).is_none() {
                end = self.scan.letter(end);
            }
            return self.push(Class::Parameter, end + usize::from(self.scan.byte(end) == b':'));
        }
        if self.scan.starts(at, b"--%") {
            let line = self.scan.src[at..].iter().position(|byte| *byte == b'\n');
            return self.push(Class::Word, line.map_or(self.scan.src.len(), |line| at + line));
        }
        let end = self.scan.word(at);
        if end > at {
            self.push(Class::Word, end);
        }
    }

    /// What touches the word before it.
    fn glue(&mut self) {
        let at = self.at;
        if self.byte(0) == b'$' && self.byte(1) == b'(' {
            return self.open(Bracket::Splice, 2, Body::Items, Next::Argument);
        }
        if let Some(end) = self.scan.variable(at) {
            return self.push(Class::Reference, end);
        }
        if let Some(text) = self.scan.string(at).filter(|text| text.code) {
            return self.text(text, Class::QuoteIn);
        }
        let end = self.scan.word(at);
        if end > at {
            self.push(Class::Piece, end);
        } else if !self.control() {
            self.value();
        }
    }

    /// What only stands between a keyword and its block.
    fn headed(&mut self, head: Head) -> bool {
        let at = self.at;
        match self.byte(0) {
            b'{' => {
                let (bracket, body) = match head {
                    Head::Switch => (Bracket::Switch, Body::Switch),
                    Head::Class => (Bracket::Block, Body::Class),
                    _ => (Bracket::Block, Body::Items),
                };
                self.open(bracket, 1, body, Next::Start);
            }
            b'(' => match head {
                Head::Based => {
                    self.head = Some(Head::Routine);
                    self.open(Bracket::Call, 1, Body::Values, Next::Argument);
                }
                Head::Routine => self.open(Bracket::Params, 1, Body::Values, Next::Argument),
                Head::Param => self.open(Bracket::Params, 1, Body::Values, Next::Start),
                Head::Each => self.open(Bracket::Each, 1, Body::Each, Next::Argument),
                Head::For => self.open(Bracket::Paren, 1, Body::For, Next::Argument),
                Head::Until => self.open(Bracket::Paren, 1, Body::Items, Next::After),
                _ => return false,
            },
            b':' if head == Head::Class => self.push(Class::Colon, at + 1),
            b':' if head == Head::Routine => {
                self.push(Class::Colon, at + 1);
                self.head = Some(Head::Based);
            }
            b',' if head == Head::Class => self.push(Class::Separator, at + 1),
            b'[' if head == Head::Catch => match self.scan.square(at) {
                Square::Type(end) => self.push(Class::Type, end),
                _ => return false,
            },
            _ if matches!(head, Head::Class | Head::Based) => {
                let end = self.scan.type_name(at);
                if end == at {
                    return false;
                }
                self.push(Class::Name, end);
            }
            _ => return false,
        }
        true
    }

    /// A member of a class, or a name of an enum.
    fn in_class(&mut self) {
        let end = self.scan.name(self.at);
        if end == self.at || self.scan.byte(self.at).is_ascii_digit() {
            let typed = self.byte(0) == b'[';
            if !self.value() {
                self.after();
            } else if typed && self.last == Class::Type {
                self.mode = Mode::Member;
            }
            return;
        }
        let mut buf = [0u8; 8];
        if matches!(lower_stack(&self.scan.src[self.at..end], &mut buf), Some(b"static" | b"hidden")) {
            return self.push(Class::Modifier, end);
        }
        self.push(Class::Name, end);
        (self.mode, self.head) = match self.scan.byte(self.scan.next(end)) {
            b'(' => (Mode::Argument, Some(Head::Routine)),
            _ => (Mode::After, None),
        };
    }

    /// A string. The code in it is cut as code.
    fn text(&mut self, text: Quoted, quote: Class) {
        let mode = self.mode;
        if !text.code {
            return self.valued(Class::Text, text.end);
        }
        self.push(quote, text.start);
        let mut next = text.start;
        while next < text.close {
            let code = self.scan.starts(next, b"$(");
            let end = match self.scan.byte(next) {
                b'`' => {
                    next = self.scan.letter(next + 1).min(text.close);
                    continue;
                }
                b'$' if code => self.scan.code(next, self.depth).filter(|_| self.depth < MAX_NESTED),
                b'$' => self.scan.variable(next),
                _ => None,
            };
            let Some(end) = end.filter(|end| *end <= text.close) else {
                next = self.scan.letter(next).min(text.close);
                continue;
            };
            self.piece(next);
            if code {
                self.push(Class::Open(Bracket::Splice), next + 2);
                cut_from(&self.scan.src[..end - 1], next + 2, self.depth + 1, &mut self.out);
                self.at = end - 1;
                self.push(Class::Close(Bracket::Splice), end);
            } else {
                self.push(Class::Reference, end);
            }
            next = end;
        }
        self.piece(text.close);
        self.push(if quote == Class::Quote { Class::Unquote } else { Class::UnquoteIn }, text.end);
        self.mode = if mode == Mode::Argument { mode } else { Mode::After };
    }

    fn piece(&mut self, end: usize) {
        if end > self.at {
            self.push(Class::Piece, end);
        }
    }
}
