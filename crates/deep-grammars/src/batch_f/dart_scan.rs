//! Where the words, numbers, operators, strings and comments of Dart end, and
//! which brackets belong together.
//!
//! The code in a string is code: `"a ${b.c()} d"` is an opening quote, a piece,
//! the tokens of `b.c()` between `${` and `}`, a piece and a closing quote. A
//! string without any is one token.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `a case b when c`
    Match,
    /// `??`
    Null,
    Either,
    Both,
    /// `==`
    Equal,
    /// `<`
    Compare,
    Or,
    Xor,
    And,
    Shift,
    Plus,
    Times,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    Comment,
    Word,
    /// A number, and a symbol: `#a.b`.
    Number,
    /// A string without code in it.
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a`
    Reference,
    /// `${`
    Code,
    CodeEnd,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// `>>` is two tokens, as in `Map<A, List<B>>`.
const OPERATORS: &[&[u8]] = &[
    b"...?", b"?..", b"...", b"<<=", b"??=", b"~/=", b"..", b"??", b"?.", b"~/", b"=>", b"==", b"!=", b"<=", b">=", b"&&", b"||", b"++",
    b"--", b"+=", b"-=", b"*=", b"/=", b"%=", b"&=", b"|=", b"^=", b"<<",
];

/// The level of an operator, or of a word that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"case" | b"when" => Level::Match,
        b"??" => Level::Null,
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"==" | b"!=" => Level::Equal,
        b"<" | b">" | b"<=" | b">=" => Level::Compare,
        b"|" => Level::Or,
        b"^" => Level::Xor,
        b"&" => Level::And,
        b"<<" => Level::Shift,
        b"+" | b"-" => Level::Plus,
        b"*" | b"/" | b"%" | b"~/" => Level::Times,
        _ => return None,
    })
}

/// The string being read: what closes it, and whether `\` and `$` are only
/// text in it.
#[derive(Clone, Copy)]
struct Quote {
    close: &'static [u8],
    raw: bool,
}

enum State {
    Text(Quote),
    /// The code in a string, and the braces open in it.
    Code(u32),
}

/// What ends a piece of a string.
enum Stop {
    Close,
    Code,
    /// The end of the file, or of the line in a string that has only one.
    Never,
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn starts_name(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_name(byte) || byte.is_ascii_digit() || byte == b'$'
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

impl Quote {
    /// The quote at `start` and its length, if one stands there.
    fn at(src: &[u8], start: usize) -> Option<(Quote, usize)> {
        let raw = at(src, start) == b'r';
        let rest = &src[start + usize::from(raw)..];
        let closes: [&'static [u8]; 4] = [b"'''", b"\"\"\"", b"'", b"\""];
        let close = closes.into_iter().find(|close| rest.starts_with(close))?;
        Some((Quote { close, raw }, close.len() + usize::from(raw)))
    }

    /// Where the piece of the string that starts at `start` ends.
    fn piece(self, src: &[u8], start: usize) -> (usize, Stop) {
        let mut end = start;
        while end < src.len() {
            let (byte, second) = (src[end], at(src, end + 1));
            if byte == b'\\' && !self.raw {
                end += 2;
            } else if src[end..].starts_with(self.close) {
                return (end, Stop::Close);
            } else if byte == b'$' && !self.raw && (second == b'{' || starts_name(second)) {
                return (end, Stop::Code);
            } else if byte == b'\n' && self.close.len() == 1 {
                return (end, Stop::Never);
            } else {
                end += 1;
            }
        }
        (src.len(), Stop::Never)
    }
}

/// The end of the comment at `start`, in which others may stand.
fn comment(src: &[u8], start: usize) -> usize {
    let (mut end, mut open) = (start + 2, 1);
    while open > 0 && end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'/', b'*') => (open, end) = (open + 1, end + 2),
            (b'*', b'/') => (open, end) = (open - 1, end + 2),
            _ => end += 1,
        }
    }
    end
}

/// `1_000.5e-3`, `0x1F`. The dots of `1.toString()` and `1..a()` belong to no
/// number.
fn number(src: &[u8], start: usize) -> usize {
    let hexadecimal = matches!(at(src, start + 1), b'x' | b'X');
    let mut dotted = at(src, start) == b'.';
    let mut end = start + usize::from(dotted);
    loop {
        end = past(src, end, |byte| byte.is_ascii_alphanumeric() || byte == b'_');
        let exponent = !hexadecimal && matches!(src[end - 1], b'e' | b'E');
        match at(src, end) {
            b'+' | b'-' if exponent => end += 1,
            b'.' if !dotted && at(src, end + 1).is_ascii_digit() => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// `#a.b`, `#+`, `#[]=`
fn symbol(src: &[u8], start: usize) -> usize {
    let mut end = past(src, start + 1, in_word);
    if end == start + 1 {
        return past(src, end, |byte| b"+-*/%~&|^<>=[]".contains(&byte));
    }
    while at(src, end) == b'.' && starts_name(at(src, end + 1)) {
        end = past(src, end + 1, in_word);
    }
    end
}

fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00 | 0x1a)
}

/// The token of code at `start`.
fn token(src: &[u8], start: usize) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    let line = || past(src, start, |byte| byte != b'\n');
    match (src[start], at(src, start + 1)) {
        (0xef, 0xbb) if start == 0 => cut(Sort::Blank, 3),
        (byte, _) if is_blank(byte) => cut(Sort::Blank, past(src, start, is_blank)),
        (b'/', b'/') => cut(Sort::Comment, line()),
        (b'/', b'*') => cut(Sort::Comment, comment(src, start)),
        (b'#', b'!') if start == 0 => cut(Sort::Comment, line()),
        (b'#', _) => cut(Sort::Number, symbol(src, start)),
        (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => cut(Sort::Number, number(src, start)),
        (byte, _) if starts_name(byte) || byte == b'$' => cut(Sort::Word, past(src, start, in_word)),
        (byte, _) if byte.is_ascii_punctuation() && byte != b'\\' => {
            let known = OPERATORS.iter().find(|op| src[start..].starts_with(op));
            // `a ?.5 : b`
            let choice = byte == b'?' && at(src, start + 1) == b'.' && at(src, start + 2).is_ascii_digit();
            cut(Sort::Operator, start + known.filter(|_| !choice).map_or(1, |op| op.len()))
        }
        _ => cut(Sort::Other, start + 1),
    }
}

/// All tokens of `src`, one after the other and without gaps.
pub fn scan(src: &[u8]) -> Vec<Raw> {
    let (mut found, mut states, mut start) = (Vec::new(), vec![State::Code(0)], 0);
    while start < src.len() {
        let next = match states.last_mut() {
            Some(State::Text(quote)) => {
                let quote = *quote;
                let (end, stop) = quote.piece(src, start);
                match stop {
                    _ if end > start => Raw { sort: Sort::Piece, start, end },
                    Stop::Close => {
                        states.pop();
                        Raw { sort: Sort::Unquote, start, end: end + quote.close.len() }
                    }
                    Stop::Code if at(src, start + 1) == b'{' => {
                        states.push(State::Code(0));
                        Raw { sort: Sort::Code, start, end: start + 2 }
                    }
                    Stop::Code => {
                        let end = past(src, start + 1, |byte| byte != b'$' && in_word(byte));
                        Raw { sort: Sort::Reference, start, end }
                    }
                    Stop::Never => {
                        states.pop();
                        continue;
                    }
                }
            }
            state => {
                let string = Quote::at(src, start).map(|(quote, length)| {
                    let (end, stop) = quote.piece(src, start + length);
                    match stop {
                        Stop::Close => (Raw { sort: Sort::Text, start, end: end + quote.close.len() }, None),
                        Stop::Code => (Raw { sort: Sort::Quote, start, end: start + length }, Some(quote)),
                        Stop::Never => (Raw { sort: Sort::Broken, start, end: end.clamp(start + 1, src.len()) }, None),
                    }
                });
                let mut next = string.as_ref().map_or_else(|| token(src, start), |(next, _)| *next);
                if let (Some(State::Code(depth)), Sort::Operator) = (state, next.sort) {
                    match src[start] {
                        b'{' => *depth += 1,
                        b'}' if *depth > 0 => *depth -= 1,
                        b'}' if states.len() > 1 => {
                            states.pop();
                            next.sort = Sort::CodeEnd;
                        }
                        _ => {}
                    }
                }
                states.extend(string.and_then(|(_, quote)| quote).map(State::Text));
                next
            }
        };
        start = next.end;
        found.push(next);
    }
    found
}

/// The index of the closer of each opener and the other way round. A bracket
/// that has none is its own.
pub fn pairs(src: &[u8], code: &[Raw]) -> Vec<usize> {
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let mut open: Vec<(usize, u8)> = Vec::new();
    for (index, token) in code.iter().enumerate() {
        let kind = match token.sort {
            Sort::Quote | Sort::Unquote => b'"',
            Sort::Code | Sort::CodeEnd => b'$',
            Sort::Operator => src[token.start],
            _ => continue,
        };
        let opener = match (token.sort, kind) {
            (Sort::Quote | Sort::Code, _) | (Sort::Operator, b'(' | b'[' | b'{') => {
                open.push((index, kind));
                continue;
            }
            (Sort::Unquote | Sort::CodeEnd, _) => kind,
            (_, b')') => b'(',
            (_, b']') => b'[',
            (_, b'}') => b'{',
            _ => continue,
        };
        // A brace closes what was left open in it; another closer only its own.
        let found = match open.last() {
            Some((_, last)) if *last == opener => Some(open.len() - 1),
            _ if matches!(opener, b'{' | b'$') => open.iter().rposition(|(_, kind)| *kind == opener),
            _ => None,
        };
        if let Some(found) = found {
            (mates[index], mates[open[found].0]) = (open[found].0, index);
            open.truncate(found);
        }
    }
    mates
}
