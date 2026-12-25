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

    /// Blanks, and after the end of a line the texts that wait for it.
    fn blank(&mut self) {
        let end = run(self.src, self.at, |byte| byte.is_ascii_whitespace() || byte == 0);
        let line = self.src[self.at..end].iter().position(|byte| *byte == b'\n');
        let Some(line) = line.filter(|_| !self.waiting.is_empty()) else { return self.push(Class::Blank, end) };
        self.push(Class::Blank, self.at + line + 1);
        for here in std::mem::take(&mut self.waiting) {
            // The line end after the last word belongs to the next text.
            let from = if self.found.last().is_some_and(|token| token.class == Class::Body) { self.at + 1 } else { self.at };
            match here.body(self.src, from).filter(|end| *end > self.at) {
                Some(end) => self.push(Class::Body, end),
                None => return,
            }
        }
    }

    /// `=head1` up to the line of its `=cut`.
    fn manual(&mut self) {
        let mut end = self.at;
        while end < self.src.len() {
            let line = run(self.src, end, |byte| byte != b'\n');
            let last = self.src[end..line].starts_with(b"=cut") && !is_word(at(self.src, end + 4));
            end = line + usize::from(!last);
            if last {
                break;
            }
        }
        self.push(Class::Comment, end);
    }

    fn quote(&mut self) {
        match Quote::at(self.src, self.at) {
            Some(quote) => self.put(Class::Text, quote.end, Want::Operator),
            None if self.byte(0) == b'/' => self.put(Class::Infix(Level::Times), self.at + 1, Want::Value),
            None => self.put(Class::Broken, run(self.src, self.at, |byte| byte != b'\n'), Want::Operator),
        }
    }

    /// `<<A`, `<$a>`, `<A>`, `<*.c>`
    fn angle(&mut self) {
        if let Some(here) = Here::at(self.src, self.at) {
            let line = run(self.src, here.end, |byte| byte != b'\n');
            if here.body(self.src, line + 1).is_some() {
                self.waiting.push(here);
                return self.put(Class::Text, here.end, Want::Operator);
            }
        }
        if self.rest().starts_with(b"<<>>") {
            return self.put(Class::Text, self.at + 4, Want::Operator);
        }
        let end = run(self.src, self.at + 1, |byte| !matches!(byte, b'>' | b'\n' | b';'));
        if at(self.src, end) == b'>' && !matches!(self.byte(1), b' ' | b'=' | b'<') {
            return self.put(Class::Text, end + 1, Want::Operator);
        }
        let length = operator(self.rest()).map_or(1, |(length, _)| length);
        self.put(Class::Infix(Level::Compare), self.at + length, Want::Value);
    }

    fn variable(&mut self) {
        let sign = self.byte(0);
        // `sub f ($, $ = 1)`
        if self.top().declares && matches!(self.byte(1), b',' | b')' | b'=' | b' ') {
            return self.put(Class::Constant, self.at + 1, Want::Operator);
        }
        match sigil(self.src, self.at, true) {
            Sigil::Cast(end) => self.put(Class::Cast, end, Want::Value),
            Sigil::Variable(end) if sign == b'&' => {
                let class = if at(self.src, blank_end(self.src, end)) == b'(' { Class::Called } else { Class::Bare };
                self.put(class, end, Want::Operator);
            }
            Sigil::Variable(end) if sign == b'*' => self.put(Class::Glob, end, Want::Operator),
            Sigil::Variable(end) => {
                let declared = (self.prior == Class::My && self.declares) || self.top().declares;
                // `print $a "b"`: what is printed follows without a comma.
                let next = run(self.src, end, |byte| byte == b' ');
                let ahead = (at(self.src, next), at(self.src, next + 1));
                let prints = self.handle == Some(true) && next > end && match ahead {
                    (b'<', b'<') => Here::at(self.src, next).is_some(),
                    (b'%' | b'&' | b'-' | b'[' | b'\\', after) => !after.is_ascii_whitespace() && after != b'=',
                    _ => false,
                };
                let class = if declared { Class::Declared } else { Class::Name };
                self.put(class, end, if prints { Want::Value } else { Want::Operator });
            }
            Sigil::None => match operator(self.rest()) {
                Some((length, level)) => self.put(level.map_or(Class::Assign, Class::Infix), self.at + length, Want::Value),
                None => self.push(Class::Other, self.at + 1),
            },
        }
    }

    fn open(&mut self, bracket: Bracket, end: usize, after: Want) {
        self.push(Class::Open(bracket), end);
        self.frames.push(Frame { bracket: Some(bracket), after, block: None, choices: 0, declares: false });
        self.want = if bracket == Bracket::Block { Want::Statement } else { Want::Value };
    }

    fn round(&mut self) {
        let waits = self.top().block.is_some();
        if waits && matches!(self.prior, Class::Routine | Class::Closure | Class::Modifier) {
            let end = run(self.src, self.at + 1, |byte| b"$@%&*;\\[]+_ \n".contains(&byte));
            if at(self.src, end) == b')' {
                return self.push(Class::Modifier, end + 1);
            }
            self.open(Bracket::Params, self.at + 1, Want::Value);
            self.top().declares = true;
            return;
        }
        let called = matches!(self.prior, Class::Called | Class::Sent);
        let result = self.want == Want::Operator && !waits && (self.holds() || self.prior == Class::Close(Bracket::Call));
        if called || result {
            return self.open(Bracket::Call, self.at + 1, Want::Operator);
        }
        let declares = self.prior == Class::My && self.declares;
        self.open(Bracket::Group, self.at + 1, Want::Operator);
        self.top().declares = declares;
    }

    fn brace(&mut self) {
        if let Some(after) = self.top().block.take() {
            return self.open(Bracket::Block, self.at + 1, after);
        }
        let hash = |cutter: &mut Self| cutter.open(Bracket::Hash, cutter.at + 1, Want::Operator);
        match self.want {
            Want::Operator if self.holds() => self.open(Bracket::Field, self.at + 1, Want::Operator),
            Want::Operator => self.open(Bracket::Block, self.at + 1, Want::Statement),
            Want::Statement if self.is_hash(false) => hash(self),
            Want::Statement => self.open(Bracket::Block, self.at + 1, Want::Statement),
            Want::Value if self.prior == Class::Cast => self.open(Bracket::Deref, self.at + 1, Want::Operator),
            Want::Value if matches!(self.prior, Class::List | Class::Open(Bracket::Call)) => {
                // In `map({ ... } @a)` the function is before the bracket.
                let given = &self.found[..=self.last];
                let known = given.iter().rev().find(|token| matches!(token.class, Class::List | Class::Called | Class::Sent));
                let word = known.map_or(&b""[..], |token| &self.src[token.start..token.end]);
                let block = match word {
                    b"print" | b"printf" | b"say" | b"exec" | b"system" | b"try" | b"catch" | b"finally" => true,
                    b"map" | b"grep" | b"sort" => !self.is_hash(false),
                    _ => self.prior == Class::List && arity(word).is_none() && !self.is_hash(true),
                };
                if block { self.open(Bracket::Block, self.at + 1, Want::Value) } else { hash(self) }
            }
            Want::Value => hash(self),
        }
    }

    /// True when the `{` here starts a hash, by what follows it, as Perl
    /// guesses. After a function that the program declares, `wide`, a block is
    /// as rare as it is after one of the language.
    fn is_hash(&self, wide: bool) -> bool {
        let first = blank_end(self.src, self.at + 1);
        let key = match at(self.src, first) {
            b'}' => return wide,
            b'"' | b'\'' => Quote::at(self.src, first).map(|quote| (quote.end, true)),
            b'%' if wide => return true,
            b'$' if wide => match sigil(self.src, first, true) {
                Sigil::Variable(end) => Some((end, false)),
                _ => None,
            },
            byte if is_word(byte) => Some((name_end(self.src, first, false), false)),
            _ => None,
        };
        let Some((end, text)) = key else { return false };
        let next = blank_end(self.src, end);
        self.src[next..].starts_with(b"=>") || (text && at(self.src, next) == b',')
    }

    fn close(&mut self, byte: u8) {
        let closes = |bracket: Option<Bracket>| match bracket {
            Some(Bracket::Group | Bracket::Call | Bracket::Params) => byte == b')',
            Some(Bracket::List | Bracket::Index) => byte == b']',
            Some(_) => byte == b'}',
            None => false,
        };
        // A brace closes what was left open in it; another closer only up to
        // the nearest brace.
        let mut found = None;
        for (index, frame) in self.frames.iter().enumerate().rev() {
            if closes(frame.bracket) {
                found = Some(index);
                break;
            }
            let braced = matches!(frame.bracket, Some(Bracket::Hash | Bracket::Field | Bracket::Block | Bracket::Deref));
            if byte != b'}' && braced {
                break;
            }
        }
        let Some(index) = found else { return self.push(Class::Other, self.at + 1) };
        let after = self.frames[index].after;
        let bracket = self.frames[index].bracket.unwrap_or(Bracket::Block);
        self.frames.truncate(index);
        self.put(Class::Close(bracket), self.at + 1, after);
    }

    /// `;`
    fn finish(&mut self) {
        if let Some(from) = self.using.take() {
            self.learn(from);
        }
        self.naming = None;
        let frame = self.top();
        (frame.block, frame.choices) = (None, 0);
        let lines = matches!(frame.bracket, None | Some(Bracket::Block | Bracket::Deref));
        self.put(Class::Semi, self.at + 1, if lines { Want::Statement } else { Want::Value });
    }

    /// The functions that the `use` from token `from` on brings.
    fn learn(&mut self, from: usize) {
        let src = self.src;
        let tokens = || self.found[from..].iter().map(|token| (token.class, &src[token.start..token.end]));
        let constant = tokens().any(|(class, text)| class == Class::Module && text == b"constant");
        let mut names: Vec<(&[u8], bool)> = Vec::new();
        for (class, text) in tokens() {
            match class {
                Class::Key if constant => names.push((text, true)),
                Class::Text => {
                    let Some(quote) = Quote::at(text, 0) else { continue };
                    let words = text[quote.first.0..quote.first.1].split(|byte| byte.is_ascii_whitespace());
                    let words = words.map(|word| word.strip_prefix(b"&").unwrap_or(word));
                    names.extend(words.filter(|word| !word.is_empty() && is_start(word[0])).map(|word| (word, constant || is_capital(word))));
                }
                _ => {}
            }
        }
        self.known.extend(names);
    }

    fn colon(&mut self) {
        if self.top().choices > 0 {
            self.top().choices -= 1;
            return self.put(Class::Otherwise, self.at + 1, Want::Value);
        }
        let name = blank_end(self.src, self.at + 1);
        if is_start(at(self.src, name)) {
            return self.attribute(name);
        }
        self.push(Class::Other, self.at + 1);
    }

    /// `: name(...)`, or `name(...)` after another.
    fn attribute(&mut self, name: usize) {
        let end = run(self.src, name, is_word);
        let given = (at(self.src, end) == b'(').then(|| super::perl_scan::delimited(self.src, end)).flatten();
        self.push(Class::Modifier, given.unwrap_or(end));
    }

    fn arrow(&mut self) {
        let next = blank_end(self.src, self.at + 2);
        let bracket = match at(self.src, next) {
            b'[' => Some(Bracket::Index),
            b'{' => Some(Bracket::Field),
            b'(' => Some(Bracket::Call),
            _ => None,
        };
        if let Some(bracket) = bracket {
            return self.open(bracket, next + 1, Want::Operator);
        }
        let all = [&b"@*"[..], b"%*", b"$*", b"&*", b"**", b"$#*"].iter().find(|all| self.src[next..].starts_with(all)).map(|all| all.len());
        let slice = matches!(at(self.src, next), b'@' | b'%') && matches!(at(self.src, next + 1), b'[' | b'{');
        match all.or(slice.then_some(1)) {
            Some(length) => self.put(Class::Every, next + length, Want::Operator),
            None => self.put(Class::Arrow, self.at + 2, Want::Value),
        }
    }
}
