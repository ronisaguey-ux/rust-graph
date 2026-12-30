//! Where the words, numbers, operators, strings and comments of D end, and
//! which brackets belong together. Stateless.

/// What an operator between two values does, from the loosest to the tightest:
/// the precedence of the D specification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `a .. b`
    Range,
    /// `||`
    Either,
    /// `&&`
    Both,
    /// `|`
    Or,
    /// `^`
    Xor,
    /// `&`
    And,
    /// `==`, `<`, `is`, `!is`, `in`, `!in`
    Compare,
    Shift,
    /// `+`, `-`, `~`
    Plus,
    Times,
    /// `^^`
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    Comment,
    Word,
    Number,
    Text,
    /// Text that never closes.
    Broken,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// Length of the longest D operator starting at `start` (always >= 1).
#[inline]
fn op_len(src: &[u8], start: usize) -> usize {
    let b0 = src[start];
    let b1 = at(src, start + 1);
    match b0 {
        b'>' => match b1 {
            b'>' => match at(src, start + 2) {
                b'>' => if at(src, start + 3) == b'=' { 4 } else { 3 },
                b'=' => 3,
                _ => 2,
            },
            b'=' => 2,
            _ => 1,
        },
        b'<' => match b1 {
            b'<' => if at(src, start + 2) == b'=' { 3 } else { 2 },
            b'=' => 2,
            _ => 1,
        },
        b'^' => match b1 {
            b'^' => if at(src, start + 2) == b'=' { 3 } else { 2 },
            b'=' => 2,
            _ => 1,
        },
        b'.' => if b1 == b'.' { if at(src, start + 2) == b'.' { 3 } else { 2 } } else { 1 },
        b'=' => if matches!(b1, b'>' | b'=') { 2 } else { 1 },
        b'!' => if b1 == b'=' { 2 } else { 1 },
        b'&' => if matches!(b1, b'&' | b'=') { 2 } else { 1 },
        b'|' => if matches!(b1, b'|' | b'=') { 2 } else { 1 },
        b'+' => if matches!(b1, b'+' | b'=') { 2 } else { 1 },
        b'-' => if matches!(b1, b'-' | b'=') { 2 } else { 1 },
        b'*' | b'/' | b'%' | b'~' => if b1 == b'=' { 2 } else { 1 },
        _ => 1,
    }
}

/// The longest character: `'\U0001F600'`, or an entity such as `'\&hellip;'`.
const CHARACTER: usize = 16;

/// The level of an operator, or of a word that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b".." => Level::Range,
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"|" => Level::Or,
        b"^" => Level::Xor,
        b"&" => Level::And,
        b"==" | b"!=" | b"<" | b">" | b"<=" | b">=" | b"is" | b"in" => Level::Compare,
        b"<<" | b">>" | b">>>" => Level::Shift,
        b"+" | b"-" | b"~" => Level::Plus,
        b"*" | b"/" | b"%" => Level::Times,
        b"^^" => Level::Power,
        _ => return None,
    })
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of the first `close` from `start` on.
fn after(src: &[u8], start: usize, close: &[u8]) -> Option<usize> {
    let rest = src.get(start..)?;
    rest.windows(close.len()).position(|window| window == close).map(|found| start + found + close.len())
}

/// The end of a string that starts with the quote at `start`.
fn quoted(src: &[u8], start: usize, escapes: bool) -> Option<usize> {
    let quote = at(src, start);
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' if escapes => end += 2,
            byte if byte == quote => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// `/+ a /+ b +/ c +/`
fn nested(src: &[u8], start: usize) -> usize {
    let (mut end, mut open) = (start + 2, 1);
    while open > 0 && end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'/', b'+') => (open, end) = (open + 1, end + 2),
            (b'+', b'/') => (open, end) = (open - 1, end + 2),
            _ => end += 1,
        }
    }
    end.min(src.len())
}

/// `q"(a (b) c)"`, `q"END`, the lines up to `END"`, and `q"/a/"`.
fn delimited(src: &[u8], start: usize) -> Option<usize> {
    let open = at(src, start + 2);
    if starts_word(open) {
        let end = past(src, start + 2, in_word);
        let mut close = vec![b'\n'];
        close.extend_from_slice(&src[start + 2..end]);
        close.push(b'"');
        return after(src, end, &close);
    }
    let close = match open {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        _ => return after(src, start + 3, &[open, b'"']),
    };
    let (mut end, mut depth) = (start + 3, 1);
    while end < src.len() {
        depth += i32::from(src[end] == open) - i32::from(src[end] == close);
        end += 1;
        if depth == 0 {
            return (at(src, end) == b'"').then_some(end + 1);
        }
    }
    None
}

/// `q{ a { b } }`: what is in it are tokens, so a brace in a string of it does
/// not count.
fn tokens_end(src: &[u8], start: usize) -> Option<usize> {
    let (mut end, mut depth) = (start, 0);
    while end < src.len() {
        // A token string in this one is braces and words like all of it.
        let token = match src[end] {
            b'q' if at(src, end + 1) == b'{' => Raw { sort: Sort::Word, start: end, end: end + 1 },
            b'i' if src[end..].starts_with(b"iq{") => Raw { sort: Sort::Word, start: end, end: end + 2 },
            _ => next(src, end),
        };
        match &src[end..token.end] {
            b"{" => depth += 1,
            b"}" => depth -= 1,
            _ => {}
        }
        end = token.end;
        if depth == 0 {
            return Some(end);
        }
    }
    None
}

/// The end of the string at `start`, if one starts there: `None` for no string,
/// `Some(None)` for one that never closes.
fn text(src: &[u8], start: usize) -> Option<Option<usize>> {
    let end = match (src[start], at(src, start + 1)) {
        (b'"', _) => quoted(src, start, true),
        (b'`', _) => quoted(src, start, false),
        (b'r', b'"') => quoted(src, start + 1, false),
        (b'x' | b'i', b'"') => quoted(src, start + 1, true),
        (b'i', b'`') => quoted(src, start + 1, false),
        (b'q', b'"') => delimited(src, start),
        (b'q', b'{') => tokens_end(src, start + 1),
        (b'i', b'q') if at(src, start + 2) == b'{' => tokens_end(src, start + 2),
        _ => return None,
    };
    // `"a"w`
    Some(end.map(|end| end + usize::from(matches!(at(src, end), b'c' | b'w' | b'd') && !in_word(at(src, end + 1)))))
}

/// `1_000.5e-3f`, `0x1.8p3`. The dots of `1 .. 2` and `1.max` belong to no number.
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X');
    let mut end = start;
    let mut dotted = at(src, start) == b'.';
    if dotted {
        end += 1;
    }
    loop {
        end = past(src, end, in_word);
        let last = src[end - 1];
        let exponent = if hexadecimal { matches!(last, b'p' | b'P') } else { matches!(last, b'e' | b'E') };
        match at(src, end) {
            b'+' | b'-' if exponent => end += 1,
            b'.' if !dotted && at(src, end + 1) != b'.' && !starts_word(at(src, end + 1)) => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00 | 0x1a)
}

/// The token at `start`.
pub fn next(src: &[u8], start: usize) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    let line = || past(src, start, |byte| byte != b'\n');
    if start == 0 && src.starts_with(b"\xef\xbb\xbf") {
        return cut(Sort::Blank, 3);
    }
    match (src[start], at(src, start + 1)) {
        (byte, _) if is_blank(byte) => cut(Sort::Blank, past(src, start, is_blank)),
        (b'/', b'/') => cut(Sort::Comment, line()),
        (b'/', b'*') => cut(Sort::Comment, after(src, start + 2, b"*/").unwrap_or(src.len())),
        (b'/', b'+') => cut(Sort::Comment, nested(src, start)),
        // `#!/usr/bin/env rdmd`, `#line 1 "a.d"`
        (b'#', _) => cut(Sort::Comment, line()),
        (b'\'', _) => match quoted(&src[..src.len().min(start + CHARACTER)], start, true) {
            Some(end) => cut(Sort::Number, end),
            None => cut(Sort::Broken, start + 1),
        },
        (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => {
            cut(Sort::Number, number_end(src, start))
        }
        (byte, _) => match text(src, start) {
            Some(Some(end)) => cut(Sort::Text, end),
            Some(None) if byte == b'"' || byte == b'`' => cut(Sort::Broken, line()),
            Some(None) => cut(Sort::Broken, src.len()),
            None if starts_word(byte) => {
                let end = past(src, start, in_word);
                // What follows `__EOF__` is not read.
                if &src[start..end] == b"__EOF__" { cut(Sort::Comment, src.len()) } else { cut(Sort::Word, end) }
            }
            None if byte.is_ascii_punctuation() && byte != b'\\' => {
                cut(Sort::Operator, start + op_len(src, start))
            }
            None => cut(Sort::Other, start + 1),
        },
    }
}

/// The index of the closer of each opener and the other way round. A bracket
/// that has none is its own.
pub fn pairs(src: &[u8], code: &[Raw]) -> Vec<usize> {
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let mut open: Vec<usize> = Vec::with_capacity(64);
    for (index, token) in code.iter().enumerate().filter(|(_, token)| token.sort == Sort::Operator) {
        let opener = match src[token.start] {
            b'(' | b'[' | b'{' => {
                open.push(index);
                continue;
            }
            b')' => b'(',
            b']' => b'[',
            b'}' => b'{',
            _ => continue,
        };
        // A brace closes what was left open in it; another closer only its own.
        let found = match open.last() {
            Some(last) if src[code[*last].start] == opener => Some(open.len() - 1),
            _ if opener == b'{' => open.iter().rposition(|index| src[code[*index].start] == opener),
            _ => None,
        };
        if let Some(found) = found {
            (mates[index], mates[open[found]]) = (open[found], index);
            open.truncate(found);
        }
    }
    mates
}
