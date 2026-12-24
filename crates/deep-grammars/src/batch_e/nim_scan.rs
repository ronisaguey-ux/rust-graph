//! Where the words, numbers, operators, strings and comments of Nim end.
//! Stateless.

/// What an operator between two values does, from the loosest to the tightest:
/// the precedence levels of the Nim manual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `->`, `=>`
    Arrow,
    /// `+=`, `&=`
    Update,
    /// `@`, `?`
    Other,
    /// `or`, `xor`
    Or,
    And,
    /// `==`, `<`, `in`, `is`, `of`, `as`
    Compare,
    /// `..`, `..<`
    Range,
    /// `&`
    Join,
    /// `+`, `-`, `|`, `~`
    Plus,
    /// `*`, `/`, `div`, `shl`
    Times,
    /// `^`, `$`
    Power,
}

/// The level of an operator, which its first and its last characters decide.
pub fn level(op: &[u8]) -> Level {
    let first = at(op, 0);
    match op {
        [_, .., b'-' | b'~' | b'=', b'>'] => Level::Arrow,
        [_, b'>'] if matches!(first, b'-' | b'~' | b'=') => Level::Arrow,
        [_, .., b'='] if !matches!(first, b'<' | b'>' | b'!' | b'=' | b'~' | b'?') => Level::Update,
        _ => match first {
            b'$' | b'^' => Level::Power,
            b'*' | b'%' | b'/' | b'\\' => Level::Times,
            b'+' | b'-' | b'~' | b'|' => Level::Plus,
            b'&' => Level::Join,
            b'.' => Level::Range,
            b'=' | b'<' | b'>' | b'!' => Level::Compare,
            _ => Level::Other,
        },
    }
}

/// The level of a word that stands between two values.
pub fn word_level(word: &[u8]) -> Option<Level> {
    match word {
        b"or" | b"xor" => Some(Level::Or),
        b"and" => Some(Level::And),
        b"in" | b"notin" | b"is" | b"isnot" | b"of" | b"as" | b"from" => Some(Level::Compare),
        b"div" | b"mod" | b"shl" | b"shr" => Some(Level::Times),
        _ => None,
    }
}

/// The byte at `index`, and 0 past the end.
pub fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn run(src: &[u8], start: usize, accept: impl Fn(u8) -> bool) -> usize {
    src[start.min(src.len())..].iter().position(|byte| !accept(*byte)).map_or(src.len(), |length| start + length)
}

pub fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

pub fn starts_word(byte: u8) -> bool {
    is_word(byte) && !byte.is_ascii_digit()
}

pub fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c')
}

pub fn is_operator(byte: u8) -> bool {
    matches!(
        byte,
        b'=' | b'+' | b'-' | b'*' | b'/' | b'<' | b'>' | b'@' | b'$' | b'~' | b'&' | b'%' | b'|' | b'!' | b'?' | b'^' | b'.' | b'\\'
    )
}

pub fn word_end(src: &[u8], start: usize) -> usize {
    run(src, start, is_word)
}

pub fn blanks_end(src: &[u8], start: usize) -> usize {
    run(src, start, is_blank)
}

/// The end of the operator at `start`. The `.` of a `.}` is not part of it.
pub fn operator_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while is_operator(at(src, end)) && !(at(src, end) == b'.' && at(src, end + 1) == b'}') {
        end += 1;
    }
    end
}

/// `` `+` ``, `` `foo=` ``: the end of a name in backticks, on one line.
pub fn quoted_end(src: &[u8], start: usize) -> Option<usize> {
    let end = run(src, start + 1, |byte| byte != b'`' && byte != b'\n');
    (at(src, end) == b'`' && end > start + 1).then_some(end + 1)
}

/// The end of a number and of its suffix: `0xFF'u8`, `1_000`, `1.5e-3'f32`.
pub fn number_end(src: &[u8], start: usize) -> usize {
    let radix = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X' | b'o' | b'b' | b'B');
    let mut end = word_end(src, start);
    if !radix {
        if at(src, end) == b'.' && at(src, end + 1).is_ascii_digit() {
            end = word_end(src, end + 1);
        }
        let exponent = matches!(at(src, end - 1), b'e' | b'E') && matches!(at(src, end), b'+' | b'-');
        if exponent && at(src, end + 1).is_ascii_digit() {
            end = word_end(src, end + 1);
        }
    }
    if at(src, end) == b'\'' && at(src, end + 1).is_ascii_alphabetic() {
        end = word_end(src, end + 1);
    }
    end
}

/// The end of the character at `start`: `'a'`, `'\n'`, `'\x41'`.
pub fn character_end(src: &[u8], start: usize) -> Option<usize> {
    let end = match at(src, start + 1) {
        b'\\' => run(src, start + 3, |byte| byte.is_ascii_alphanumeric()),
        b'\n' | 0 => return None,
        first => run(src, start + 2, |byte| first >= 0x80 && (0x80..0xc0).contains(&byte)),
    };
    (at(src, end) == b'\'').then_some(end + 1)
}

/// The end of the string whose first quote is at `start`, and whether it
/// closes. In a `raw` one `""` is a quote and a backslash is a backslash.
pub fn string_end(src: &[u8], start: usize, raw: bool) -> (usize, bool) {
    if src[start..].starts_with(b"\"\"\"") {
        let mut end = start + 3;
        while end < src.len() {
            if src[end..].starts_with(b"\"\"\"") && at(src, end + 3) != b'"' {
                return (end + 3, true);
            }
            end += 1;
        }
        return (end, false);
    }
    let mut end = start + 1;
    loop {
        match at(src, end) {
            b'"' if raw && at(src, end + 1) == b'"' => end += 2,
            b'"' => return (end + 1, true),
            b'\\' if !raw && !matches!(at(src, end + 1), 0 | b'\n') => end += 2,
            b'\n' => return (end, false),
            _ if end >= src.len() => return (src.len(), false),
            _ => end += 1,
        }
    }
}

/// The end of the comment at `start`: `# a`, or `#[ a ]#`, which nests.
pub fn comment_end(src: &[u8], start: usize) -> usize {
    let (open, close): (&[u8], &[u8]) = match (at(src, start + 1), at(src, start + 2)) {
        (b'[', _) => (b"#[", b"]#"),
        (b'#', b'[') => (b"##[", b"]##"),
        _ => return run(src, start, |byte| byte != b'\n'),
    };
    let (mut end, mut depth) = (start + open.len(), 1);
    while end < src.len() {
        if src[end..].starts_with(close) {
            end += close.len();
            depth -= 1;
            if depth == 0 {
                return end;
            }
        } else if src[end..].starts_with(open) {
            end += open.len();
            depth += 1;
        } else {
            end += 1;
        }
    }
    end
}

/// What stands between a token and the next one.
pub struct Gap {
    pub next: usize,
    /// The next token is the first of its line, or the file ends.
    pub breaks: bool,
    /// How far right that token stands.
    pub column: u32,
}

pub fn gap(src: &[u8], start: usize) -> Gap {
    let (mut next, mut breaks, mut line) = (start, false, start);
    loop {
        match at(src, next) {
            b'\n' => {
                next += 1;
                (breaks, line) = (true, next);
            }
            b'#' => next = comment_end(src, next),
            byte if is_blank(byte) => next += 1,
            _ => break,
        }
    }
    let column = |at: u32, byte: &u8| if *byte == b'\t' { (at / 8 + 1) * 8 } else { at + 1 };
    Gap { next, breaks: breaks || next >= src.len(), column: src[line..next].iter().fold(0, column) }
}
