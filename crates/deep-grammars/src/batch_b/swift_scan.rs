//! Where the words, numbers, operators, strings and comments of Swift end, and
//! which brackets belong together.
//!
//! The code in a string is code: `"a \(b.c()) d"` is an opening quote, a piece,
//! the tokens of `b.c()` between `\(` and `)`, a piece and a closing quote. A
//! string without any is one token.
//!
//! What an operator does is in the blanks around it: `a - b` has one on both
//! sides, `-b` and `a!` on one.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// An operator that a program declares.
    Own,
    Either,
    Both,
    Compare,
    /// `??`
    Fallback,
    /// `...`, `..<`
    Range,
    Plus,
    Times,
    /// `<<`
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    /// Also a line such as `#if DEBUG`.
    Comment,
    Word,
    /// `#selector`, `#expect`
    Macro,
    Number,
    /// A string without code in it, or a regular expression.
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `\(` in a string, and the `)` that closes it.
    Code,
    CodeEnd,
    /// `<A, B<C>>`
    Generics,
    /// A bracket, a dot, a comma and the like, `=` and `->`.
    Mark,
    /// An operator, by the blanks around it.
    Infix,
    Prefix,
    Postfix,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// The level of an operator between two values.
pub fn level(op: &[u8]) -> Level {
    match op {
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"<" | b"<=" | b">" | b">=" | b"==" | b"!=" | b"===" | b"!==" | b"~=" | b".==" | b".!=" => Level::Compare,
        b"??" => Level::Fallback,
        b"..." | b"..<" => Level::Range,
        b"+" | b"-" | b"&+" | b"&-" | b"|" | b"^" => Level::Plus,
        b"*" | b"/" | b"%" | b"&*" | b"&" => Level::Times,
        b"<<" | b">>" | b"&<<" | b"&>>" => Level::Shift,
        _ => Level::Own,
    }
}

/// The string being read: how many `#` stand around it, and what closes it.
#[derive(Clone, Copy)]
struct Quote {
    hashes: usize,
    triple: bool,
}

enum State {
    Text(Quote),
    /// The code in a string, and the `(` open in it.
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

/// The character at `index` and its length.
fn character(src: &[u8], index: usize) -> (char, usize) {
    let rest = &src[index..src.len().min(index + 4)];
    let valid = match std::str::from_utf8(rest) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&rest[..error.valid_up_to()]).unwrap_or_default(),
    };
    valid.chars().next().map_or(('\0', 1), |first| (first, first.len_utf8()))
}

/// The length of the operator character at `index`, or 0.
fn operates(src: &[u8], index: usize) -> usize {
    match at(src, index) {
        b'/' | b'=' | b'-' | b'+' | b'!' | b'*' | b'%' | b'<' | b'>' | b'&' | b'|' | b'^' | b'~' | b'?' => 1,
        0x80.. => match character(src, index) {
            (
                '\u{a1}'..='\u{a7}' | '\u{a9}' | '\u{ab}' | '\u{ac}' | '\u{ae}' | '\u{b0}' | '\u{b1}' | '\u{b6}' | '\u{bb}' | '\u{bf}'
                | '\u{d7}' | '\u{f7}' | '\u{2016}' | '\u{2017}' | '\u{2020}'..='\u{2027}' | '\u{2030}'..='\u{203e}'
                | '\u{2041}'..='\u{2053}' | '\u{2055}'..='\u{205e}' | '\u{2190}'..='\u{23ff}' | '\u{2500}'..='\u{2775}'
                | '\u{2794}'..='\u{2bff}' | '\u{2e00}'..='\u{2e7f}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3020}' | '\u{3030}',
                length,
            ) => length,
            _ => 0,
        },
        _ => 0,
    }
}

fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00)
}

fn in_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of the word at `start`, which an operator such as `±` ends too.
fn word_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while in_word(at(src, end)) && operates(src, end) == 0 {
        end += if src[end] < 0x80 { 1 } else { character(src, end).1 };
    }
    end.min(src.len())
}

/// The end of a comment, and comments nest.
fn comment_end(src: &[u8], start: usize) -> usize {
    let (mut depth, mut end) = (0, start);
    while end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'/', b'*') => (depth, end) = (depth + 1, end + 2),
            (b'*', b'/') => (depth, end) = (depth - 1, end + 2),
            _ => end += 1,
        }
        if depth == 0 {
            return end;
        }
    }
    src.len()
}

impl Quote {
    /// The quote at `start` and its length, if one stands there.
    fn at(src: &[u8], start: usize) -> Option<(Quote, usize)> {
        let hashes = past(src, start, |byte| byte == b'#') - start;
        let open = start + hashes;
        let triple = src[open..].starts_with(b"\"\"\"");
        (at(src, open) == b'"').then_some((Quote { hashes, triple }, hashes + if triple { 3 } else { 1 }))
    }

    /// The length of the closing quote at `index`, or 0.
    fn closes(self, src: &[u8], index: usize) -> usize {
        let quotes = if self.triple { 3 } else { 1 };
        let closed = (0..quotes).all(|step| at(src, index + step) == b'"')
            && (0..self.hashes).all(|step| at(src, index + quotes + step) == b'#');
        if closed { quotes + self.hashes } else { 0 }
    }

    /// True for the backslash of `\n`, or of `\#n` in a string with a `#`.
    fn escapes(self, src: &[u8], index: usize) -> bool {
        src[index] == b'\\' && (0..self.hashes).all(|step| at(src, index + 1 + step) == b'#')
    }

    /// Where the piece of the string that starts at `start` ends.
    fn piece(self, src: &[u8], start: usize) -> (usize, Stop) {
        let mut end = start;
        while end < src.len() {
            if self.escapes(src, end) {
                if at(src, end + 1 + self.hashes) == b'(' {
                    return (end, Stop::Code);
                }
                end += 2 + self.hashes;
            } else if self.closes(src, end) > 0 {
                return (end, Stop::Close);
            } else if src[end] == b'\n' && !self.triple {
                return (end, Stop::Never);
            } else {
                end += 1;
            }
        }
        (src.len(), Stop::Never)
    }
}

/// The end of `/a b/` or `#/a b/#`, if one starts at `start`: it stands on one
/// line, and no blank comes after its first `/` or before its last.
fn regex_end(src: &[u8], start: usize) -> Option<usize> {
    let hashes = past(src, start, |byte| byte == b'#') - start;
    let first = start + hashes + 1;
    if at(src, start + hashes) != b'/' || hashes == 0 && matches!(at(src, first), b' ' | b'\t' | b')' | b',' | b'/' | b'*') {
        return None;
    }
    let (mut end, mut open, mut class) = (first, 0, false);
    while end < src.len() {
        match src[end] {
            b'\n' if hashes == 0 || at(src, first) != b'\n' => return None,
            b'\\' => end += 1,
            b'[' => class = true,
            b']' => class = false,
            b'(' if !class => open += 1,
            b')' if !class && open == 0 && hashes == 0 => return None,
            b')' if !class => open -= 1,
            b'/' if (0..hashes).all(|step| at(src, end + 1 + step) == b'#') => {
                return (hashes > 0 || !matches!(src[end - 1], b' ' | b'\t')).then_some(end + 1 + hashes);
            }
            _ => {}
        }
        end += 1;
    }
    None
}

/// `1_000.5e-3`, `0x1F.8p2`. The dots of `1...2` and `1.max()` belong to no
/// number.
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start + 1) == b'x';
    let (mut dotted, mut end) = (false, start);
    loop {
        end = past(src, end, |byte| byte.is_ascii_alphanumeric() || byte == b'_');
        let exponent = if hexadecimal { b"pP" } else { b"eE" }.contains(&src[end - 1]);
        match at(src, end) {
            b'+' | b'-' if exponent && at(src, end + 1).is_ascii_digit() => end += 1,
            b'.' if !dotted && at(src, end + 1).is_ascii_digit() => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// The end of the line that starts at `start` with a directive. A condition goes
/// on in the next line after `||` and `&&`.
fn directive_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    loop {
        end = past(src, end, |byte| byte != b'\n');
        let line = src[start..end].trim_ascii_end();
        if end == src.len() || !(line.ends_with(b"||") || line.ends_with(b"&&")) {
            return end;
        }
        end += 1;
    }
}

/// The words before which the arguments of a type may end.
fn follows_type(word: &[u8]) -> bool {
    matches!(word, b"where" | b"in" | b"else" | b"as" | b"is" | b"async" | b"throws" | b"rethrows")
}
