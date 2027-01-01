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
    pub start: u32,
    pub end: u32,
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

#[inline(always)]
fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

#[inline(always)]
fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

#[inline(always)]
fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

#[inline(always)]
fn past(src: &[u8], mut i: usize, holds: impl Fn(u8) -> bool) -> usize {
    let len = src.len();
    while i < len && holds(src[i]) {
        i += 1;
    }
    i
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
            b'q' if at(src, end + 1) == b'{' => Raw { sort: Sort::Word, start: end as u32, end: (end + 1) as u32 },
            b'i' if src[end..].starts_with(b"iq{") => Raw { sort: Sort::Word, start: end as u32, end: (end + 2) as u32 },
            _ => next(src, end),
        };
        let tend = token.end as usize;
        match &src[end..tend] {
            b"{" => depth += 1,
            b"}" => depth -= 1,
            _ => {}
        }
        end = tend;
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

#[inline(always)]
fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00 | 0x1a)
}

/// The token at `start`.
#[inline]
pub fn next(src: &[u8], start: usize) -> Raw {
    let len = src.len();
    let cut = |sort: Sort, end: usize| Raw {
        sort,
        start: start as u32,
        end: end.clamp(start + 1, len) as u32,
    };
    let line = || past(src, start, |byte| byte != b'\n');
    let b0 = src[start];
    if start == 0 && b0 == 0xef && src.starts_with(b"\xef\xbb\xbf") {
        return cut(Sort::Blank, 3);
    }
    match b0 {
        b' ' | b'\t' | b'\n' | b'\r' | 0x0c | 0x0b | 0x00 | 0x1a => {
            cut(Sort::Blank, past(src, start + 1, is_blank))
        }
        b'a'..=b'z' | b'A'..=b'Z' | b'_' | 0x80..=0xff => {
            if matches!(b0, b'r' | b'x' | b'i' | b'q') {
                if let Some(res) = text(src, start) {
                    return match res {
                        Some(end) => cut(Sort::Text, end),
                        None => cut(Sort::Broken, len),
                    };
                }
            }
            let end = past(src, start + 1, in_word);
            // What follows `__EOF__` is not read.
            if end - start == 7 && &src[start..end] == b"__EOF__" {
                cut(Sort::Comment, len)
            } else {
                cut(Sort::Word, end)
            }
        }
        b'0'..=b'9' => cut(Sort::Number, number_end(src, start)),
        b'"' | b'`' => match text(src, start) {
            Some(Some(end)) => cut(Sort::Text, end),
            _ => cut(Sort::Broken, line()),
        },
        b'/' => match at(src, start + 1) {
            b'/' => cut(Sort::Comment, line()),
            b'*' => cut(Sort::Comment, after(src, start + 2, b"*/").unwrap_or(len)),
            b'+' => cut(Sort::Comment, nested(src, start)),
            _ => cut(Sort::Operator, start + op_len(src, start)),
        },
        // `#!/usr/bin/env rdmd`, `#line 1 "a.d"`
        b'#' => cut(Sort::Comment, line()),
        b'\'' => match quoted(&src[..len.min(start + CHARACTER)], start, true) {
            Some(end) => cut(Sort::Number, end),
            None => cut(Sort::Broken, start + 1),
        },
        b'.' if at(src, start + 1).is_ascii_digit() => cut(Sort::Number, number_end(src, start)),
        _ if b0.is_ascii_punctuation() && b0 != b'\\' => {
            cut(Sort::Operator, start + op_len(src, start))
        }
        _ => cut(Sort::Other, start + 1),
    }
}

/// The index of the closer of each opener and the other way round. A bracket
/// that has none is its own. Reuses `mates` and `open` scratch buffers.
pub fn pairs_into(src: &[u8], code: &[Raw], mates: &mut Vec<u32>, open: &mut Vec<u32>) {
    mates.clear();
    mates.extend(0..code.len() as u32);
    open.clear();
    for (index, token) in code.iter().enumerate() {
        if token.sort != Sort::Operator {
            continue;
        }
        let opener = match src[token.start as usize] {
            b'(' | b'[' | b'{' => {
                open.push(index as u32);
                continue;
            }
            b')' => b'(',
            b']' => b'[',
            b'}' => b'{',
            _ => continue,
        };
        // A brace closes what was left open in it; another closer only its own.
        let found = match open.last() {
            Some(&last) if src[code[last as usize].start as usize] == opener => Some(open.len() - 1),
            _ if opener == b'{' => open.iter().rposition(|&idx| src[code[idx as usize].start as usize] == opener),
            _ => None,
        };
        if let Some(found) = found {
            let open_idx = open[found];
            mates[index] = open_idx;
            mates[open_idx as usize] = index as u32;
            open.truncate(found);
        }
    }
}
