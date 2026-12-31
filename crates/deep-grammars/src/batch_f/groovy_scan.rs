//! Where the words, numbers, operators, strings and comments of Groovy end, and
//! which brackets belong together.
//!
//! The code in a string is code: `"a ${b.c()} d"` is an opening quote, a piece,
//! the tokens of `b.c()` between `${` and `}`, a piece and a closing quote. A
//! string without any is one token.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `?:`
    Elvis,
    Either,
    Both,
    Or,
    Xor,
    And,
    /// `==`, `<=>`, `=~`, `<`, `in`
    Compare,
    /// `<<`, `..`
    Shift,
    Plus,
    Times,
    /// `**`
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    Comment,
    Word,
    Number,
    /// A string without code in it.
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a.b`
    Reference,
    /// `${`, also with the `->` of `${-> a}`.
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

/// Length of the longest Groovy operator at `start`, with `>>` kept as two
/// tokens as in `Map<A, List<B>>`.
#[inline]
fn operator_len(src: &[u8], start: usize) -> usize {
    let rest = &src[start..];
    let len = match rest[0] {
        b'<' => {
            if rest.starts_with(b"<..<") { 4 }
            else if rest.starts_with(b"<<=") || rest.starts_with(b"<=>") || rest.starts_with(b"<..") { 3 }
            else if rest.starts_with(b"<=") || rest.starts_with(b"<<") { 2 }
            else { 1 }
        }
        b'*' => {
            if rest.starts_with(b"**=") || rest.starts_with(b"*?.") { 3 }
            else if rest.starts_with(b"*=") || rest.starts_with(b"*.") || rest.starts_with(b"*:") || rest.starts_with(b"**") { 2 }
            else { 1 }
        }
        b'=' => {
            if rest.starts_with(b"===") || rest.starts_with(b"==~") { 3 }
            else if rest.starts_with(b"==") || rest.starts_with(b"=~") { 2 }
            else { 1 }
        }
        b'!' => {
            if rest.starts_with(b"!==") { 3 }
            else if rest.starts_with(b"!=") { 2 }
            else { 1 }
        }
        b'.' => {
            if rest.starts_with(b"...") || rest.starts_with(b"..<") { 3 }
            else if rest.starts_with(b".&") || rest.starts_with(b".@") || rest.starts_with(b"..") { 2 }
            else { 1 }
        }
        b'?' => {
            if rest.starts_with(b"??.") || rest.starts_with(b"?.@") { 3 }
            else if rest.starts_with(b"?=") || rest.starts_with(b"?:") || rest.starts_with(b"?.") { 2 }
            else { 1 }
        }
        b'-' => if matches!(rest.get(1), Some(b'>' | b'-' | b'=')) { 2 } else { 1 },
        b'>' => if rest.get(1) == Some(&b'=') { 2 } else { 1 },
        b'&' => if matches!(rest.get(1), Some(b'&' | b'=')) { 2 } else { 1 },
        b'|' => if matches!(rest.get(1), Some(b'|' | b'=')) { 2 } else { 1 },
        b'+' => if matches!(rest.get(1), Some(b'+' | b'=')) { 2 } else { 1 },
        b'/' | b'%' | b'^' => if rest.get(1) == Some(&b'=') { 2 } else { 1 },
        b':' => if rest.get(1) == Some(&b':') { 2 } else { 1 },
        _ => 1,
    };
    // `a ? .5 : b`, `a *.5`
    if len > 1 && rest[len - 1] == b'.' && at(src, start + len).is_ascii_digit() && !(len == 2 && rest[0] == b'.') {
        1
    } else {
        len
    }
}

/// The level of an operator, or of a word that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"?:" => Level::Elvis,
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"|" => Level::Or,
        b"^" => Level::Xor,
        b"&" => Level::And,
        b"==" | b"!=" | b"===" | b"!==" | b"=~" | b"==~" | b"<=>" | b"<" | b">" | b"<=" | b">=" | b"in" => Level::Compare,
        b"<<" | b".." | b"..<" | b"<.." | b"<..<" => Level::Shift,
        b"+" | b"-" => Level::Plus,
        b"*" | b"/" | b"%" => Level::Times,
        b"**" => Level::Power,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Style {
    /// `'a'`, `'''a'''`
    Plain,
    /// `"a"`, `"""a"""`
    Double,
    /// `/a/`
    Slashy,
    /// `$/a/$`
    Dollar,
}

/// The string being read: its style and what closes it.
#[derive(Clone, Copy)]
struct Quote {
    style: Style,
    close: &'static [u8],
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

/// The end of the first `close` from `start` on.
fn after(src: &[u8], start: usize, close: &[u8]) -> Option<usize> {
    let rest = src.get(start..)?;
    rest.windows(close.len()).position(|window| window == close).map(|found| start + found + close.len())
}

impl Quote {
    /// The quote at `start` and its length, if one stands there.
    fn at(src: &[u8], start: usize, operand: bool) -> Option<(Quote, usize)> {
        let rest = &src[start..];
        let quote = |style, close: &'static [u8], length| Some((Quote { style, close }, length));
        match at(src, start) {
            _ if rest.starts_with(b"'''") => quote(Style::Plain, b"'''", 3),
            _ if rest.starts_with(b"\"\"\"") => quote(Style::Double, b"\"\"\"", 3),
            b'\'' => quote(Style::Plain, b"'", 1),
            b'"' => quote(Style::Double, b"\"", 1),
            // After a value a `/` divides.
            b'/' if !operand => quote(Style::Slashy, b"/", 1),
            b'$' if !operand && at(src, start + 1) == b'/' => quote(Style::Dollar, b"/$", 2),
            _ => None,
        }
    }

    /// Where the piece of the string that starts at `start` ends.
    fn piece(self, src: &[u8], start: usize) -> (usize, Stop) {
        let line = self.close == b"'" || self.close == b"\"";
        let mut end = start;
        while end < src.len() {
            let (byte, second) = (src[end], at(src, end + 1));
            let escaped = match self.style {
                Style::Plain | Style::Double => byte == b'\\',
                Style::Slashy => byte == b'\\' && second == b'/',
                Style::Dollar => byte == b'$' && matches!(second, b'$' | b'/'),
            };
            if escaped {
                end += 2;
            } else if src[end..].starts_with(self.close) {
                return (end, Stop::Close);
            } else if byte == b'$' && self.style != Style::Plain && (second == b'{' || starts_name(second)) {
                return (end, Stop::Code);
            } else if byte == b'\n' && line {
                return (end, Stop::Never);
            } else {
                end += 1;
            }
        }
        (src.len(), Stop::Never)
    }
}

/// `$a.b.c`
fn reference(src: &[u8], start: usize) -> usize {
    let word = |from: usize| past(src, from, |byte| starts_name(byte) || byte.is_ascii_digit());
    let mut end = word(start + 1);
    while at(src, end) == b'.' && starts_name(at(src, end + 1)) {
        end = word(end + 1);
    }
    end
}

/// `${`, `${ ->`
fn code(src: &[u8], start: usize) -> usize {
    let next = past(src, start + 2, |byte| byte.is_ascii_whitespace());
    if src[next..].starts_with(b"->") { next + 2 } else { start + 2 }
}

/// `1_000.5e-3f`, `0x1F`, `10G`. The dots of `1..2` and `1.max()` belong to no
/// number.
fn number_end(src: &[u8], start: usize) -> usize {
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

fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00 | 0x1a)
}

/// The words after which a value begins.
fn expects(word: &[u8]) -> bool {
    matches!(
        word,
        b"return" | b"in" | b"case" | b"assert" | b"throw" | b"else" | b"do" | b"as" | b"instanceof" | b"new"
    )
}

/// The token of code at `start`.
fn token(src: &[u8], start: usize) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    let line = || past(src, start, |byte| byte != b'\n');
    match (src[start], at(src, start + 1)) {
        (0xef, 0xbb) if start == 0 => cut(Sort::Blank, 3),
        (byte, _) if is_blank(byte) => cut(Sort::Blank, past(src, start, is_blank)),
        (b'/', b'/') => cut(Sort::Comment, line()),
        (b'/', b'*') => cut(Sort::Comment, after(src, start + 2, b"*/").unwrap_or(src.len())),
        (b'#', b'!') if start == 0 => cut(Sort::Comment, line()),
        // A backslash joins two lines.
        (b'\\', b'\n') => cut(Sort::Comment, start + 2),
        (b'\\', b'\r') if at(src, start + 2) == b'\n' => cut(Sort::Comment, start + 3),
        (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => {
            cut(Sort::Number, number_end(src, start))
        }
        (byte, _) if starts_name(byte) || byte == b'$' => cut(Sort::Word, past(src, start, in_word)),
        (byte, _) if byte.is_ascii_punctuation() && byte != b'\\' => {
            cut(Sort::Operator, start + operator_len(src, start))
        }
        _ => cut(Sort::Other, start + 1),
    }
}

/// All tokens of `src`, one after the other and without gaps.
pub fn scan(src: &[u8]) -> Vec<Raw> {
    let (mut found, mut states, mut start) = (Vec::with_capacity(src.len() / 4 + 8), vec![State::Code(0)], 0);
    // The last token ends a value.
    let mut operand = false;
    // A `/` that nothing closes divides, and so does every one after it.
    let mut slashes = true;
    while start < src.len() {
        let next = match states.last_mut() {
            Some(State::Text(quote)) => {
                let quote = *quote;
                let (end, stop) = quote.piece(src, start);
                match stop {
                    _ if end > start => Raw { sort: Sort::Piece, start, end },
                    Stop::Close => {
                        states.pop();
                        operand = true;
                        Raw { sort: Sort::Unquote, start, end: end + quote.close.len() }
                    }
                    Stop::Code if at(src, start + 1) == b'{' => {
                        states.push(State::Code(0));
                        operand = false;
                        Raw { sort: Sort::Code, start, end: code(src, start) }
                    }
                    Stop::Code => Raw { sort: Sort::Reference, start, end: reference(src, start) },
                    Stop::Never => {
                        states.pop();
                        continue;
                    }
                }
            }
            state => {
                let quote = Quote::at(src, start, operand || !slashes);
                let quote = quote.filter(|_| !matches!((src[start], at(src, start + 1)), (b'/', b'/' | b'*')));
                let string = quote.and_then(|(quote, length)| {
                    let (end, stop) = quote.piece(src, start + length);
                    match (stop, quote.style) {
                        (Stop::Close, _) => Some((Raw { sort: Sort::Text, start, end: end + quote.close.len() }, None)),
                        (Stop::Code, _) => Some((Raw { sort: Sort::Quote, start, end: start + length }, Some(quote))),
                        (Stop::Never, Style::Slashy | Style::Dollar) => {
                            slashes = false;
                            None
                        }
                        (Stop::Never, _) => Some((Raw { sort: Sort::Broken, start, end: end.max(start + 1) }, None)),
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
                operand = match next.sort {
                    Sort::Blank | Sort::Comment => operand,
                    Sort::Word => !expects(&src[start..next.end]),
                    Sort::Operator => matches!(&src[start..next.end], b")" | b"]" | b"}" | b"++" | b"--"),
                    _ => true,
                };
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
    let mut open: Vec<(usize, u8)> = Vec::with_capacity(32);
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
