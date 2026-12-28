//! Where the names, numbers, strings, types and words of PowerShell end. What
//! each of them is where it stands is decided in `powershell_tokens`. Std only.
//!
//! The marks a word processor writes are the ones it replaces: a curly quote
//! quotes and a long dash is a `-`.

use std::cell::Cell;

/// How deep strings with code in them may stand in each other.
const MAX_NESTED: u32 = 24;

/// A string: where what it says starts and ends, and where it ends itself.
#[derive(Clone, Copy, Debug)]
pub struct Quoted {
    pub start: usize,
    pub close: usize,
    pub end: usize,
    /// There is code in it.
    pub code: bool,
}

/// What a `[` before a value opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Square {
    /// `[A.B[C]]`, up to its end.
    Type(usize),
    /// `[A.B(c)]`, up to the end of the name.
    Mark(usize),
    Other,
}

pub struct Scanner<'a> {
    pub src: &'a [u8],
    /// How far may still be looked ahead into the code of strings. A file of
    /// nothing but openings is not read again from each of them.
    fuel: Cell<usize>,
}

/// True for the bytes of a name. A letter outside of ASCII is one of it.
fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

/// The bytes that end a word wherever they stand.
fn is_delimiter(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b'{' | b'}' | b'(' | b')' | b';' | b',' | b'|' | b'&' | b'<' | b'>')
}

impl<'a> Scanner<'a> {
    pub fn new(src: &'a [u8]) -> Scanner<'a> {
        Scanner { src, fuel: Cell::new(src.len().saturating_mul(32)) }
    }

    pub fn byte(&self, at: usize) -> u8 {
        self.src.get(at).copied().unwrap_or(0)
    }

    pub fn starts(&self, at: usize, text: &[u8]) -> bool {
        self.src.get(at..).is_some_and(|rest| rest.starts_with(text))
    }

    /// The end of the letter at `at`.
    pub fn letter(&self, at: usize) -> usize {
        let mut end = at + 1;
        while self.byte(end) & 0xC0 == 0x80 {
            end += 1;
        }
        end.min(self.src.len())
    }

    /// The end of what the backtick at `at` escapes: `` `n ``, `` `u{2195} ``.
    pub fn escape(&self, at: usize) -> usize {
        let hex = self.src.get(at + 3..).unwrap_or_default().iter().take_while(|byte| byte.is_ascii_hexdigit()).count();
        let long = hex > 0 && self.starts(at + 1, b"u{") && self.byte(at + 3 + hex) == b'}';
        if long { at + 4 + hex } else { self.letter(at + 1) }
    }

    /// The length of the dash at `at`, or 0.
    pub fn dash(&self, at: usize) -> usize {
        match self.byte(at) {
            b'-' => 1,
            0xE2 if self.byte(at + 1) == 0x80 && matches!(self.byte(at + 2), 0x93..=0x95) => 3,
            _ => 0,
        }
    }

    /// Whether the quote at `at` reads code, and its length.
    pub fn quote(&self, at: usize) -> Option<(bool, usize)> {
        match self.byte(at) {
            b'"' => Some((true, 1)),
            b'\'' => Some((false, 1)),
            0xE2 if self.byte(at + 1) == 0x80 => match self.byte(at + 2) {
                0x98..=0x9B => Some((false, 3)),
                0x9C..=0x9E => Some((true, 3)),
                _ => None,
            },
            _ => None,
        }
    }

    /// The end of the blanks at `at`. A backtick before a line end is one.
    pub fn blank(&self, mut at: usize) -> usize {
        loop {
            at += match self.byte(at) {
                b' ' | b'\t' | b'\r' | 0x0B | 0x0C => 1,
                0xC2 if self.byte(at + 1) == 0xA0 => 2,
                0xEF if self.starts(at, b"\xEF\xBB\xBF") => 3,
                b'`' if self.byte(at + 1) == b'\n' => 2,
                b'`' if self.starts(at + 1, b"\r\n") => 3,
                _ => return at,
            };
        }
    }

    /// The end of the comment that a `#` or a `<#` at `at` starts.
    pub fn comment(&self, at: usize) -> Option<usize> {
        let rest = self.src.get(at..)?;
        if rest.starts_with(b"<#") {
            let close = rest.windows(2).skip(2).position(|pair| pair == b"#>");
            return Some(close.map_or(self.src.len(), |close| at + close + 4));
        }
        rest.starts_with(b"#").then(|| at + rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len()))
    }

    /// Where the next thing that is neither blank nor a comment starts.
    pub fn next(&self, mut at: usize) -> usize {
        loop {
            let end = self.blank(at);
            at = match self.byte(end) {
                b'\n' => end + 1,
                b'#' | b'<' => match self.comment(end) {
                    Some(end) => end,
                    None => return end,
                },
                _ => return end,
            };
        }
    }

    /// The end of the letters, digits and `_` at `at`.
    pub fn name(&self, mut at: usize) -> usize {
        while is_name(self.byte(at)) && self.dash(at) == 0 && self.quote(at).is_none() && self.blank(at) == at {
            at = self.letter(at);
        }
        at
    }

    /// The end of the variable at `at`: `$a`, `$a:b`, `${a b}`, `$_`, `$?`. The
    /// `:` of `$a::b` and of `$a: ` is no part of it, nor is the `?` of `$a?.b`.
    pub fn variable(&self, at: usize) -> Option<usize> {
        if self.byte(at) != b'$' {
            return None;
        }
        match self.byte(at + 1) {
            b'$' | b'?' | b'^' => return Some(at + 2),
            b'{' => {
                let mut next = at + 2;
                while next < self.src.len() && !matches!(self.byte(next), b'}' | b'\n') {
                    next = if self.byte(next) == b'`' { self.escape(next) } else { self.letter(next) };
                }
                return (next > at + 2 && self.byte(next) == b'}').then_some(next + 1);
            }
            _ => {}
        }
        let end = self.name(at + 1);
        if end == at + 1 {
            return None;
        }
        let far = match self.byte(end + 1) {
            b'?' if self.byte(end) == b':' => end + 2,
            _ if self.byte(end) == b':' => self.name(end + 1),
            _ => end,
        };
        let mut end = if far > end + 1 { far } else { end };
        while self.byte(end) == b'?' && !matches!(self.byte(end + 1), b'.' | b'[') {
            end += 1;
        }
        Some(end)
    }

    /// True when code starts at `at` in a string or in a word.
    pub fn is_code(&self, at: usize) -> bool {
        self.byte(at) == b'$' && (self.byte(at + 1) == b'(' || self.variable(at).is_some())
    }

    /// The string at `at`, if it closes.
    pub fn string(&self, at: usize) -> Option<Quoted> {
        self.string_in(at, 0)
    }

    fn string_in(&self, at: usize, depth: u32) -> Option<Quoted> {
        let (reads, length) = self.quote(at)?;
        let start = at + length;
        let (mut next, mut code) = (start, false);
        while next < self.src.len() {
            match self.quote(next) {
                Some((kind, length)) if kind == reads => {
                    if self.quote(next + length).is_none_or(|(kind, _)| kind != reads) {
                        return Some(Quoted { start, close: next, end: next + length, code });
                    }
                    next += 2 * length;
                    continue;
                }
                _ => {}
            }
            next = match self.byte(next) {
                b'`' if reads => self.letter(next + 1),
                b'$' if reads && self.is_code(next) => {
                    code = true;
                    self.code(next, depth).unwrap_or(next + 1)
                }
                _ => self.letter(next),
            };
        }
        None
    }

    /// The end of the `$(...)` at `at`.
    pub fn code(&self, at: usize, depth: u32) -> Option<usize> {
        if self.byte(at + 1) != b'(' || depth >= MAX_NESTED {
            return None;
        }
        let (mut next, mut open) = (at + 2, 1);
        while next < self.src.len() {
            self.fuel.set(self.fuel.get().checked_sub(1)?);
            let fresh = !is_name(self.byte(next - 1));
            next = match self.byte(next) {
                b'(' => {
                    open += 1;
                    next + 1
                }
                b')' => {
                    open -= 1;
                    if open == 0 {
                        return Some(next + 1);
                    }
                    next + 1
                }
                b'`' => self.letter(next + 1),
                b'#' if fresh => self.comment(next).unwrap_or(next + 1),
                b'<' => self.comment(next).unwrap_or(next + 1),
                b'@' if self.quote(next + 1).is_some() => self.here(next).map_or(next + 1, |text| text.end),
                _ if self.quote(next).is_some() => self.string_in(next, depth + 1).map_or_else(|| self.letter(next), |text| text.end),
                _ => self.letter(next),
            };
        }
        None
    }

    /// The text between `@"` and the `"@` that starts a line.
    pub fn here(&self, at: usize) -> Option<Quoted> {
        let (reads, length) = self.quote(at + 1).filter(|_| self.byte(at) == b'@')?;
        let line = self.blank(at + 1 + length);
        if self.byte(line) != b'\n' {
            return None;
        }
        let start = at + 1 + length;
        let (mut next, mut code) = (line, false);
        while next < self.src.len() {
            if self.byte(next) == b'\n' {
                if let Some((kind, length)) = self.quote(next + 1).filter(|(_, length)| self.byte(next + 1 + length) == b'@') {
                    if kind == reads {
                        return Some(Quoted { start, close: next + 1, end: next + length + 2, code });
                    }
                }
            }
            code |= reads && self.is_code(next);
            next = if reads && self.byte(next) == b'`' && self.byte(next + 1) != b'\n' { self.letter(next + 1) } else { self.letter(next) };
        }
        None
    }

    /// The end of the number at `at`: `1`, `0x1F`, `1.5e3`, `10mb`. What a letter
    /// follows is the name of a program: `7z`.
    pub fn number(&self, at: usize) -> Option<usize> {
        let digits = |mut at: usize| {
            while self.byte(at).is_ascii_digit() {
                at += 1;
            }
            at
        };
        let mut end = if matches!(self.src.get(at..at + 2), Some(b"0x" | b"0X" | b"0b" | b"0B")) {
            let mut end = at + 2;
            while self.byte(end).is_ascii_hexdigit() {
                end += 1;
            }
            end
        } else {
            let mut end = digits(at);
            if self.byte(end) == b'.' && self.byte(end + 1).is_ascii_digit() {
                end = digits(end + 1);
            } else if end > at && self.byte(end) == b'.' && self.byte(end + 1) != b'.' && self.name(end + 1) == end + 1 {
                end += 1;
            }
            if matches!(self.byte(end), b'e' | b'E') {
                let sign = usize::from(matches!(self.byte(end + 1), b'+' | b'-'));
                if self.byte(end + 1 + sign).is_ascii_digit() {
                    end = digits(end + 1 + sign);
                }
            }
            end
        };
        if end == at {
            return None;
        }
        while matches!(self.byte(end).to_ascii_lowercase(), b'u' | b'l' | b's' | b'y' | b'n' | b'd') {
            end += 1;
        }
        if matches!(self.byte(end).to_ascii_lowercase(), b'k' | b'm' | b'g' | b't' | b'p') && self.byte(end + 1).eq_ignore_ascii_case(&b'b') {
            end += 2;
        }
        (self.name(end) == end).then_some(end)
    }

    /// What the `[` at `at` opens where a value may start.
    pub fn square(&self, at: usize) -> Square {
        let first = self.next(at + 1);
        if !is_name(self.byte(first)) || self.byte(first).is_ascii_digit() {
            return Square::Other;
        }
        let (mut next, mut open, mut named) = (first, 1, first);
        while next < self.src.len() {
            match self.byte(next) {
                b'[' => open += 1,
                b']' => {
                    open -= 1;
                    if open == 0 {
                        return Square::Type(next + 1);
                    }
                }
                b'(' if open == 1 => return Square::Mark(named),
                byte if is_name(byte) || matches!(byte, b'.' | b'+' | b'`') => {
                    next = self.letter(next);
                    named = next;
                    continue;
                }
                byte if byte.is_ascii_whitespace() || matches!(byte, b',' | b'=' | b'-' | b'*' | b'&') => {}
                _ => return Square::Other,
            }
            next += 1;
        }
        Square::Other
    }

    /// The end of the word at `at`, up to where code starts in it. A string
    /// without code is part of the word it touches.
    pub fn word(&self, at: usize) -> usize {
        let mut next = at;
        while next < self.src.len() && !is_delimiter(self.byte(next)) {
            next = match self.byte(next) {
                b'`' if self.blank(next) > next => break,
                b'`' => self.escape(next),
                b'$' if self.is_code(next) => break,
                _ => match self.quote(next).and_then(|_| self.string(next)) {
                    Some(text) if text.code => break,
                    Some(text) => text.end,
                    None if self.blank(next) > next => break,
                    None => self.letter(next),
                },
            };
        }
        next.min(self.src.len())
    }

    /// The end of the name of a type that stands without brackets around it.
    pub fn type_name(&self, at: usize) -> usize {
        let (mut next, mut open) = (at, 0);
        loop {
            match self.byte(next) {
                b'[' => open += 1,
                b']' if open > 0 => open -= 1,
                b',' if open > 0 => {}
                byte if is_name(byte) || matches!(byte, b'.' | b'+' | b'`') => {}
                _ => return next,
            }
            next = self.letter(next);
        }
    }
}
