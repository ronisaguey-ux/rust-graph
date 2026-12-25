//! Where the names, numbers, quotes and here-documents of Perl end, and which
//! code stands in a text.
//!
//! What a character means depends on whether a value or an operator may follow;
//! `perl_tokens` knows that. What is here only finds an end.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `or`, `xor`
    Or,
    And,
    /// `..`, `...`
    Range,
    /// `||`, `//`
    Either,
    Both,
    /// `|`, `^`, `&`
    Bits,
    Equal,
    Compare,
    /// `<<`
    Shift,
    Plus,
    Times,
    /// `=~`
    Bind,
    Power,
}

/// How many values a function takes that is written without brackets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arity {
    None,
    /// At most one, which ends before a comparison.
    One,
    Many,
}

pub fn is_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

pub fn is_word(byte: u8) -> bool {
    is_start(byte) || byte.is_ascii_digit()
}

pub fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

/// The end of the bytes from `start` on that `holds` is true for.
pub fn run(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start.min(src.len())..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of `a`, `A::b` and, in code, `A'b`.
pub fn name_end(src: &[u8], start: usize, code: bool) -> usize {
    let mut end = run(src, start, is_word);
    loop {
        let next = match at(src, end) {
            b':' if at(src, end + 1) == b':' && at(src, end + 2) != b'$' => end + 2,
            b'\'' if code && end > start && is_start(at(src, end + 1)) => end + 1,
            _ => return end,
        };
        end = run(src, next, is_word);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sigil {
    /// `$a`, `@a::b`, `${a}`, `$#a`, `$!`
    Variable(usize),
    /// The sign before what is looked up: `@` in `@$a` and `@{ ... }`.
    Cast(usize),
    None,
}

/// What the sign at `start` begins.
pub fn sigil(src: &[u8], start: usize, code: bool) -> Sigil {
    let sign = src[start];
    let from = if src[start..].starts_with(b"$#") && matches!(at(src, start + 2), b'$' | b'{' | b':' | b'_' | b'a'..=b'z' | b'A'..=b'Z') {
        start + 2
    } else {
        start + 1
    };
    if matches!(&src[start..], [b'$', b'#', b'+' | b'-', ..]) {
        return Sigil::Variable(start + 3);
    }
    // `$ {a}` in code is `${a}`.
    let blanks = if code { run(src, from, |byte| byte == b' ') } else { from };
    let from = if matches!(at(src, blanks), b'$' | b'{') || (sign == b'$' && is_start(at(src, blanks))) { blanks } else { from };
    match at(src, from) {
        b':' if at(src, from + 1) == b':' && (code || is_start(at(src, from + 2))) => Sigil::Variable(name_end(src, from, code)),
        byte if is_start(byte) => Sigil::Variable(name_end(src, from, code)),
        b'0'..=b'9' if matches!(sign, b'$' | b'@' | b'*') => Sigil::Variable(run(src, from, |byte| byte.is_ascii_digit())),
        b'^' if sign != b'&' && matches!(at(src, from + 1), b'A'..=b'Z') => Sigil::Variable(from + 2),
        b'{' => {
            let inner = run(src, from + 1, |byte| byte.is_ascii_whitespace());
            let end = match at(src, inner) {
                b'^' => run(src, inner + 1, is_word),
                byte if is_word(byte) => name_end(src, inner, code),
                _ => return Sigil::Cast(from),
            };
            let close = run(src, end, |byte| byte.is_ascii_whitespace());
            if at(src, close) == b'}' && sign != b'&' { Sigil::Variable(close + 1) } else { Sigil::Cast(from) }
        }
        b'$' => match at(src, from + 1) {
            b'$' | b'{' | b':' => Sigil::Cast(from),
            byte if is_word(byte) => Sigil::Cast(from),
            _ if matches!(sign, b'$' | b'*') => Sigil::Variable(from + 1),
            _ => Sigil::Cast(from),
        },
        b'+' | b'-' if matches!(sign, b'@' | b'%') && from == start + 1 => Sigil::Variable(from + 1),
        b'!' if sign == b'%' => Sigil::Variable(from + 1),
        byte if matches!(sign, b'$' | b'*') && byte.is_ascii_punctuation() && (byte != b'#' || sign == b'*') => {
            // In a text these end it, or stand for the end of a line.
            let sign = code || !matches!(byte, b'(' | b')' | b'|' | b'"' | b'\\');
            if sign { Sigil::Variable(from + 1) } else { Sigil::None }
        }
        _ => Sigil::None,
    }
}

pub fn number_end(src: &[u8], start: usize) -> usize {
    let digits = |start| run(src, start, |byte| byte.is_ascii_digit() || byte == b'_');
    if src[start] == b'0' && matches!(at(src, start + 1), b'x' | b'X' | b'b' | b'B' | b'o') {
        return run(src, start + 2, |byte| byte.is_ascii_hexdigit() || byte == b'_');
    }
    let mut end = digits(start);
    // `1..5` is a range, `1.2.3` a version.
    while at(src, end) == b'.' && at(src, end + 1) != b'.' && !is_start(at(src, end + 1)) {
        end = digits(end + 1);
    }
    if matches!(at(src, end), b'e' | b'E') {
        let from = end + 1 + usize::from(matches!(at(src, end + 1), b'+' | b'-'));
        if at(src, from).is_ascii_digit() {
            return digits(from);
        }
    }
    end
}

/// The end of what is no code: blanks and comments.
pub fn blank_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    loop {
        end = run(src, end, |byte| byte.is_ascii_whitespace());
        if at(src, end) != b'#' {
            return end;
        }
        end = run(src, end, |byte| byte != b'\n');
    }
}

/// The end of the text whose delimiter is at `start`, past the one that closes
/// it. Brackets nest.
pub fn delimited(src: &[u8], start: usize) -> Option<usize> {
    let open = *src.get(start)?;
    let close = match open {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        _ => open,
    };
    let (mut depth, mut end) = (0usize, start + 1);
    loop {
        match *src.get(end)? {
            b'\\' if open != b'\\' => end += 1,
            byte if byte == close && depth == 0 => return Some(end + 1),
            byte if byte == close => depth -= 1,
            byte if byte == open => depth += 1,
            _ => {}
        }
        end += 1;
    }
}

/// A text with its delimiters: `"a"`, `q(a)`, `s{a}{b}gx`, `/a/`, `<$a>`.
#[derive(Clone, Copy, Debug)]
pub struct Quote {
    /// `q`, `m`, `s`, `"`, `<`: what it does.
    pub does: u8,
    /// What stands between the first two delimiters.
    pub first: (usize, usize),
    pub second: Option<(usize, usize)>,
    /// Where the letters after it start.
    pub flags: usize,
    pub end: usize,
    /// It is written with `'`, which reads no code.
    pub plain: bool,
}

/// The words that open a text.
pub fn quotes(word: &[u8]) -> bool {
    matches!(word, b"q" | b"qq" | b"qw" | b"qx" | b"qr" | b"m" | b"s" | b"tr" | b"y")
}

impl Quote {
    /// The text that starts at `start`, if it ends.
    pub fn at(src: &[u8], start: usize) -> Option<Quote> {
        let word = run(src, start, |byte| byte.is_ascii_lowercase());
        let does = match &src[start..word] {
            b"" => src[start],
            b"q" => b'\'',
            b"qq" => b'"',
            b"qx" => b'`',
            b"qw" => b'w',
            b"qr" | b"m" => b'/',
            b"tr" | b"y" => b'y',
            _ => b's',
        };
        let mut open = word;
        if at(src, open) != b'#' && word > start {
            open = blank_end(src, open);
        }
        if is_word(at(src, open)) {
            return None;
        }
        let end = delimited(src, open)?;
        let mut found = Quote { does, first: (open + 1, end - 1), second: None, flags: end, end, plain: at(src, open) == b'\'' };
        if matches!(does, b's' | b'y') {
            // `s/a/b/` has one delimiter between its parts, `s{a} {b}` two.
            let from = if matches!(at(src, open), b'(' | b'[' | b'{' | b'<') { blank_end(src, end) } else { end - 1 };
            let end = delimited(src, from)?;
            found = Quote { second: Some((from + 1, end - 1)), flags: end, end, ..found };
        }
        if matches!(does, b's' | b'y' | b'/') {
            found.end = run(src, found.flags, |byte| byte.is_ascii_lowercase());
        }
        Some(found)
    }

    /// True when it writes what it is applied to: `s/a/b/`, not `s/a/b/r`.
    pub fn writes(&self, src: &[u8]) -> bool {
        matches!(self.does, b's' | b'y') && !src[self.flags..self.end].contains(&b'r')
    }

    /// The code in it, and whether each part is code as a whole.
    pub fn codes(&self, src: &[u8]) -> Vec<(usize, usize)> {
        if self.plain || matches!(self.does, b'\'' | b'w' | b'y') {
            return Vec::new();
        }
        let pattern = matches!(self.does, b'/' | b's');
        let mut found = codes(src, self.first, pattern);
        if let Some(second) = self.second {
            if src[self.flags..self.end].contains(&b'e') {
                found.push(second);
            } else {
                found.extend(codes(src, second, false));
            }
        }
        found
    }
}

/// The code in a text that reads some: `$a`, `$a->{b}[0]`, `@{[ f() ]}`. In a
/// `pattern` a `$` may be the end of a line and `[` a set of letters.
pub fn codes(src: &[u8], (start, end): (usize, usize), pattern: bool) -> Vec<(usize, usize)> {
    let src = &src[..end];
    let (mut found, mut from) = (Vec::new(), start);
    while from < end {
        match src[from] {
            b'\\' => from += 2,
            b'$' | b'@' => match variable(src, from, pattern) {
                Some(stop) => {
                    found.push((from, stop));
                    from = stop;
                }
                None => from += 1,
            },
            _ => from += 1,
        }
    }
    found
}

/// The end of the variable at `start` of a text, with what is looked up in it.
fn variable(src: &[u8], start: usize, pattern: bool) -> Option<usize> {
    let mut end = start;
    loop {
        end = match sigil(src, end, false) {
            Sigil::Variable(stop) => {
                // `a@-b` is no variable, nor is `$` before the end of a line.
                let named = src[start + 1..stop].iter().any(|byte| is_word(*byte));
                if !named && (src[start] == b'@' || pattern) {
                    return None;
                }
                break end = stop;
            }
            Sigil::Cast(stop) if at(src, stop) == b'{' => break end = delimited(src, stop)?,
            Sigil::Cast(stop) => stop,
            Sigil::None => return None,
        };
    }
    loop {
        let open = if src[end..].starts_with(b"->") && matches!(at(src, end + 2), b'[' | b'{') { end + 2 } else { end };
        if src[end..].starts_with(b"->@*") {
            return Some(end + 4);
        }
        if !matches!(at(src, open), b'[' | b'{') {
            return Some(end);
        }
        match delimited(src, open) {
            Some(stop) if picks(&src[open..stop], pattern) => end = stop,
            _ => return Some(end),
        }
    }
}

/// True when the brackets after a variable pick an element of it.
fn picks(bracket: &[u8], pattern: bool) -> bool {
    let inner = &bracket[1..bracket.len() - 1];
    if inner.is_empty() {
        return false;
    }
    let digits = |text: &[u8]| text.iter().all(|byte| byte.is_ascii_digit());
    match bracket[0] {
        _ if !pattern => true,
        b'{' => !inner.split(|byte| *byte == b',').all(digits),
        _ => {
            let text = inner.strip_prefix(b"-").unwrap_or(inner);
            digits(text) || (text[0] == b'$' && text[1..].iter().all(|byte| is_word(*byte)))
        }
    }
}

/// `<<A`, `<<"A"`, `<<~A`
#[derive(Clone, Copy, Debug)]
pub struct Here {
    /// The word that ends it.
    pub tag: (usize, usize),
    /// The last line may be indented.
    pub indented: bool,
    pub end: usize,
}

impl Here {
    pub fn at(src: &[u8], start: usize) -> Option<Here> {
        if !src[start..].starts_with(b"<<") {
            return None;
        }
        let indented = at(src, start + 2) == b'~';
        let from = start + 2 + usize::from(indented);
        let quote = run(src, from, |byte| byte == b' ');
        if matches!(at(src, quote), b'"' | b'\'') {
            let end = delimited(src, quote)?;
            return Some(Here { tag: (quote + 1, end - 1), indented, end });
        }
        let end = run(src, from, is_word);
        is_start(at(src, from)).then_some(Here { tag: (from, end), indented, end })
    }

    /// The end of the lines from `start` on that belong to it, with the last.
    pub fn body(&self, src: &[u8], start: usize) -> Option<usize> {
        let tag = &src[self.tag.0..self.tag.1];
        let mut line = start;
        while line < src.len() {
            let end = run(src, line, |byte| byte != b'\n');
            let mut text = src[line..end].strip_suffix(b"\r").unwrap_or(&src[line..end]);
            if self.indented {
                text = text.trim_ascii_start();
            }
            if text == tag {
                return Some(end);
            }
            line = end + 1;
        }
        None
    }
}

/// The functions of the language itself.
pub fn arity(word: &[u8]) -> Option<Arity> {
    match word {
        b"time" | b"times" | b"wait" | b"wantarray" | b"fork" | b"getppid" | b"getlogin" | b"break" | b"__FILE__" | b"__LINE__"
        | b"__PACKAGE__" | b"__SUB__" | b"__CLASS__" => Some(Arity::None),
        b"abs" | b"alarm" | b"caller" | b"chdir" | b"chomp" | b"chop" | b"chr" | b"chroot" | b"close" | b"closedir" | b"cos" | b"dbmclose"
        | b"defined" | b"delete" | b"do" | b"each" | b"eof" | b"eval" | b"evalbytes" | b"exists" | b"exit" | b"exp" | b"fc" | b"fileno"
        | b"getc" | b"getgrgid" | b"getgrnam" | b"gethostbyname" | b"getpeername" | b"getpgrp" | b"getprotobyname" | b"getpwnam"
        | b"getpwuid" | b"getsockname" | b"glob" | b"gmtime" | b"hex" | b"int" | b"keys" | b"lc" | b"lcfirst" | b"length" | b"localtime"
        | b"lock" | b"log" | b"lstat" | b"oct" | b"ord" | b"pop" | b"pos" | b"prototype" | b"quotemeta" | b"rand" | b"readdir"
        | b"readline" | b"readlink" | b"readpipe" | b"ref" | b"require" | b"reset" | b"rewinddir" | b"rmdir" | b"scalar" | b"shift"
        | b"sin" | b"sleep" | b"sqrt" | b"srand" | b"stat" | b"study" | b"tell" | b"telldir" | b"tied" | b"uc" | b"ucfirst" | b"umask"
        | b"undef" | b"untie" | b"values" => Some(Arity::One),
        b"accept" | b"atan2" | b"bind" | b"binmode" | b"bless" | b"chmod" | b"chown" | b"connect" | b"crypt" | b"dbmopen" | b"die"
        | b"exec" | b"fcntl" | b"flock" | b"formline" | b"getpriority" | b"getsockopt" | b"grep" | b"index" | b"ioctl" | b"join"
        | b"kill" | b"link" | b"listen" | b"map" | b"mkdir" | b"open" | b"opendir" | b"pack" | b"pipe" | b"print" | b"printf" | b"push"
        | b"read" | b"recv" | b"rename" | b"reverse" | b"rindex" | b"say" | b"seek" | b"seekdir" | b"select" | b"send" | b"setpgrp"
        | b"setpriority" | b"setsockopt" | b"shutdown" | b"socket" | b"socketpair" | b"sort" | b"splice" | b"split" | b"sprintf"
        | b"substr" | b"symlink" | b"syscall" | b"sysopen" | b"sysread" | b"sysseek" | b"system" | b"syswrite" | b"tie" | b"truncate"
        | b"unlink" | b"unpack" | b"unshift" | b"utime" | b"vec" | b"waitpid" | b"warn" => Some(Arity::Many),
        _ => None,
    }
}

/// The operator of letters or signs at the start of `text`, how long it is and
/// how tightly it holds. None for one that assigns.
pub fn operator(text: &[u8]) -> Option<(usize, Option<Level>)> {
    const SIGNS: &[(&[u8], Option<Level>)] = &[
        (b"<=>", Some(Level::Equal)),
        (b"**=", None),
        (b"||=", None),
        (b"&&=", None),
        (b"//=", None),
        (b"<<=", None),
        (b">>=", None),
        (b"|.=", None),
        (b"&.=", None),
        (b"^.=", None),
        (b"...", Some(Level::Range)),
        (b"..", Some(Level::Range)),
        (b"||", Some(Level::Either)),
        (b"//", Some(Level::Either)),
        (b"^^", Some(Level::Either)),
        (b"&&", Some(Level::Both)),
        (b"==", Some(Level::Equal)),
        (b"!=", Some(Level::Equal)),
        (b"~~", Some(Level::Equal)),
        (b"=~", Some(Level::Bind)),
        (b"!~", Some(Level::Bind)),
        (b"<=", Some(Level::Compare)),
        (b">=", Some(Level::Compare)),
        (b"<<", Some(Level::Shift)),
        (b">>", Some(Level::Shift)),
        (b"**", Some(Level::Power)),
        (b"|.", Some(Level::Bits)),
        (b"&.", Some(Level::Bits)),
        (b"^.", Some(Level::Bits)),
        (b"+=", None),
        (b"-=", None),
        (b"*=", None),
        (b"/=", None),
        (b"%=", None),
        (b".=", None),
        (b"|=", None),
        (b"&=", None),
        (b"^=", None),
        (b"=", None),
        (b"<", Some(Level::Compare)),
        (b">", Some(Level::Compare)),
        (b"|", Some(Level::Bits)),
        (b"^", Some(Level::Bits)),
        (b"&", Some(Level::Bits)),
        (b"+", Some(Level::Plus)),
        (b"-", Some(Level::Plus)),
        (b".", Some(Level::Plus)),
        (b"*", Some(Level::Times)),
        (b"/", Some(Level::Times)),
        (b"%", Some(Level::Times)),
    ];
    SIGNS.iter().find(|(sign, _)| text.starts_with(sign)).map(|(sign, level)| (sign.len(), *level))
}

/// The level of an operator that is a word.
pub fn wordy(word: &[u8]) -> Option<Level> {
    match word {
        b"or" | b"xor" => Some(Level::Or),
        b"and" => Some(Level::And),
        b"eq" | b"ne" | b"cmp" => Some(Level::Equal),
        b"lt" | b"gt" | b"le" | b"ge" | b"isa" => Some(Level::Compare),
        b"x" => Some(Level::Times),
        _ => None,
    }
}
