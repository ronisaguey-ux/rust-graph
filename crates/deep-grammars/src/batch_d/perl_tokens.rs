//! What each token of Perl is where it stands.
//!
//! The grammar and the line reader cut with this file. It goes through the
//! source once and knows at every point whether a statement, a value or an
//! operator may follow. That decides what `/`, `<<`, `%`, `{` or `x` is, whether
//! a word is a key, a class or a function, and whether that function takes what
//! follows. Functions that the file declares or imports count from there on, as
//! they do for Perl itself.

use std::collections::HashMap;

use super::perl_scan::{
    arity, at, blank_end, is_start, is_word, name_end, number_end, operator, quotes, run, sigil, wordy, Arity, Here, Level, Quote, Sigil,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// `( ... )` around values.
    Group,
    /// What a function is given.
    Call,
    /// The parameters of a signature.
    Params,
    List,
    Hash,
    /// `$a[0]`, `$a->[0]`
    Index,
    /// `$a{b}`, `$a->{b}`
    Field,
    Block,
    /// `@{ ... }`
    Deref,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    /// Also what no program reads: POD, formats, what follows `__END__`.
    Comment,
    /// The lines of a `<<A`, which stand in the middle of something else.
    Body,
    /// `$a`, `@a`, `%a`, `$#a`
    Name,
    /// The same where it is declared.
    Declared,
    /// `*a`
    Glob,
    /// The sign before a reference that is followed: `@` in `@$a`.
    Cast,
    /// A number, a file handle, `next LINE`.
    Constant,
    /// A word that stands for itself: `a =>`, `{a}`.
    Key,
    /// A text of any form, and `<$a>`.
    Text,
    /// A text that never ends.
    Broken,
    /// The name of a class, before what is called on it.
    Owner,
    /// A function that is given nothing.
    Bare,
    /// A function before its brackets.
    Called,
    /// A function before its one value.
    Unary,
    /// A function before its values.
    List,
    /// `new` in `new A(1)`.
    Indirect,
    /// `a` in `$x->a`
    Method,
    /// `a` in `$x->a(1)`
    Sent,
    /// `->@*`
    Every,
    /// The words that start a statement, and `my` there.
    Keyword,
    /// `if`, `for` and their like after a statement.
    Tail,
    /// `my`, `our`, `local`, `state` in a value.
    My,
    Return,
    Not,
    /// `sub`, `do` and `eval` before a block that is a value.
    Closure,
    Do,
    Eval,
    /// `require A::B`
    Require,
    /// The module of a `use`, the name of a package and of a `sub`.
    Module,
    Title,
    Routine,
    /// A prototype or an attribute.
    Modifier,
    Label,
    Open(Bracket),
    Close(Bracket),
    /// `,`, `=>`
    Comma,
    Semi,
    Arrow,
    Assign,
    Infix(Level),
    Prefix,
    Postfix,
    Choice,
    Otherwise,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What may follow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Want {
    Statement,
    Value,
    Operator,
}

struct Frame {
    bracket: Option<Bracket>,
    /// What may follow the bracket that closes it.
    after: Want,
    /// The next `{` opens a block, and what may follow that.
    block: Option<Want>,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The names in it are declared.
    declares: bool,
}

struct Cutter<'a> {
    src: &'a [u8],
    at: usize,
    found: Vec<Token>,
    frames: Vec<Frame>,
    want: Want,
    /// The last token that is code, and where it is in `found`.
    prior: Class,
    last: usize,
    /// The functions known so far, and whether each takes nothing.
    known: HashMap<&'a [u8], bool>,
    /// The texts that start after this line.
    waiting: Vec<Here>,
    /// What the next word names.
    naming: Option<Class>,
    /// `my` and not `local` came last.
    declares: bool,
    /// Where the `use` being read starts.
    using: Option<usize>,
    /// A file handle may follow, and after `print` its values.
    handle: Option<bool>,
}

fn is_tail(word: &[u8]) -> bool {
    matches!(word, b"if" | b"unless" | b"while" | b"until" | b"for" | b"foreach")
}

/// True for a word in capitals: a constant or a file handle.
fn is_capital(word: &[u8]) -> bool {
    word[0].is_ascii_uppercase() && word.iter().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || *byte == b'_')
}

/// The functions that take a file handle first, and whether they print to it.
fn takes_handle(word: &[u8]) -> Option<bool> {
    match word {
        b"print" | b"printf" | b"say" => Some(true),
        b"open" | b"close" | b"binmode" | b"eof" | b"fileno" | b"opendir" | b"readdir" | b"closedir" | b"rewinddir" | b"seek" | b"tell"
        | b"flock" | b"read" | b"sysread" | b"syswrite" | b"sysopen" | b"sysseek" | b"truncate" | b"stat" | b"lstat" | b"select"
        | b"socket" | b"bind" | b"connect" | b"listen" | b"accept" | b"shutdown" | b"send" | b"recv" | b"pipe" | b"fcntl" | b"ioctl"
        | b"readline" | b"getc" | b"tie" | b"untie" | b"tied" => Some(false),
        _ => None,
    }
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let root = Frame { bracket: None, after: Want::Statement, block: None, choices: 0, declares: false };
    let mut cutter = Cutter {
        src,
        at: 0,
        found: Vec::new(),
        frames: vec![root],
        want: Want::Statement,
        prior: Class::Semi,
        last: 0,
        known: HashMap::new(),
        waiting: Vec::new(),
        naming: None,
        declares: false,
        using: None,
        handle: None,
    };
    while cutter.at < src.len() {
        cutter.step();
    }
    cutter.found
}

impl<'a> Cutter<'a> {
    fn push(&mut self, class: Class, end: usize) {
        let end = end.clamp(self.at + 1, self.src.len());
        if !matches!(class, Class::Blank | Class::Comment | Class::Body) {
            (self.prior, self.last) = (class, self.found.len());
            if class != Class::Open(Bracket::Call) {
                self.handle = None;
            }
        }
        self.found.push(Token { class, start: self.at, end });
        self.at = end;
    }

    /// A token and what may follow it.
    fn put(&mut self, class: Class, end: usize, want: Want) {
        self.push(class, end);
        self.want = want;
    }

    fn byte(&self, ahead: usize) -> u8 {
        at(self.src, self.at + ahead)
    }

    fn rest(&self) -> &'a [u8] {
        &self.src[self.at..]
    }

    fn top(&mut self) -> &mut Frame {
        let last = self.frames.len() - 1;
        &mut self.frames[last]
    }

    /// The text of the last token that is code.
    fn before(&self) -> &'a [u8] {
        self.found.get(self.last).map_or(b"", |token| &self.src[token.start..token.end])
    }

    /// True after a bracket or a name in which something can be looked up.
    fn holds(&self) -> bool {
        let closed = matches!(self.prior, Class::Close(Bracket::Index | Bracket::Field | Bracket::Deref));
        closed || matches!(self.prior, Class::Name | Class::Declared | Class::Every | Class::Glob)
    }

    fn step(&mut self) {
        let byte = self.byte(0);
        let first = self.at == 0 || self.src[self.at - 1] == b'\n';
        let value = self.want != Want::Operator;
        match byte {
            _ if byte.is_ascii_whitespace() || byte == 0 => self.blank(),
            b'#' => self.push(Class::Comment, run(self.src, self.at, |byte| byte != b'\n')),
            b'=' if first && self.byte(1).is_ascii_alphabetic() => self.manual(),
            _ if is_start(byte) => self.word(),
            b'0'..=b'9' => self.put(Class::Constant, number_end(self.src, self.at), Want::Operator),
            b'.' if value && self.byte(1).is_ascii_digit() => self.put(Class::Constant, number_end(self.src, self.at), Want::Operator),
            b'.' if value && self.rest().starts_with(b"...") => self.put(Class::Constant, self.at + 3, Want::Operator),
            b'"' | b'\'' | b'`' => self.quote(),
            b'/' if value => self.quote(),
            b'<' if value => self.angle(),
            b'$' | b'@' => self.variable(),
            b'%' | b'&' | b'*' if value => self.variable(),
            b'(' => self.round(),
            b'[' => {
                let bracket = if value { Bracket::List } else { Bracket::Index };
                self.open(bracket, self.at + 1, Want::Operator);
            }
            b'{' => self.brace(),
            b')' | b']' | b'}' => self.close(byte),
            b',' => self.put(Class::Comma, self.at + 1, Want::Value),
            b';' => self.finish(),
            b':' if (value || self.naming.is_some()) && self.byte(1) == b':' && is_start(self.byte(2)) => self.word(),
            b':' => self.colon(),
            b'?' => {
                self.top().choices += 1;
                self.put(Class::Choice, self.at + 1, Want::Value);
            }
            b'=' if self.byte(1) == b'>' => self.put(Class::Comma, self.at + 2, Want::Value),
            b'-' if self.byte(1) == b'>' => self.arrow(),
            b'+' | b'-' if self.byte(1) == byte => {
                let class = if value { Class::Prefix } else { Class::Postfix };
                self.push(class, self.at + 2);
            }
            b'-' if value => self.minus(),
            b'+' | b'!' | b'~' | b'\\' if value => self.put(Class::Prefix, self.at + 1, Want::Value),
            _ => match operator(self.rest()) {
                Some((length, level)) => self.put(level.map_or(Class::Assign, Class::Infix), self.at + length, Want::Value),
                None => self.push(Class::Other, self.at + 1),
            },
        }
    }
}
