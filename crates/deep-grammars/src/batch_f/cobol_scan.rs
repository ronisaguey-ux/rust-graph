//! Cuts the code of a COBOL source into words, numbers, texts and marks.
//!
//! What a word means where it stands is decided in `cobol_tokens`. A word or a
//! text that goes on in the next line is one piece, with all that stands
//! between its halves.

use std::collections::BTreeMap;

use super::cobol_lines::{has_continuation, lines, Kind, Line};
use super::cobol_words::{known, Group};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Word,
    Number,
    Text,
    /// A text without its end.
    Broken,
    Picture,
    /// `==a==`
    Pseudo,
    Period,
    Open,
    Close,
    /// An operator.
    Mark,
    Colon,
    /// No character of the language.
    Stray,
}

#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub start: usize,
    pub end: usize,
    pub sort: Sort,
    /// The word of the language it is, in capitals, or nothing.
    pub word: &'static str,
    pub group: Option<Group>,
    /// The first piece of its line, and how far from the start of the code.
    pub first: bool,
    pub margin: usize,
}

pub struct Scan {
    pub pieces: Vec<Piece>,
    /// What the words that go on in another line say, by their start.
    pub joined: BTreeMap<usize, Vec<u8>>,
    pub fixed: bool,
}

/// What stands around the piece that is read.
#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Around {
    #[default]
    Code,
    /// After `PIC`.
    Picture,
    /// Up to the period of a `COPY` or a `REPLACE`: `==` holds a text.
    Copy,
    /// After `EXEC`, and what follows it.
    Exec,
    Sql,
    Cics,
}

struct Scanner<'a> {
    src: &'a [u8],
    lines: Vec<Line>,
    /// The line that is read, and the byte in it.
    line: usize,
    at: usize,
    around: Around,
    scan: Scan,
}

pub fn scan(src: &[u8]) -> Scan {
    let (lines, fixed) = lines(src);
    let cap = lines.len().saturating_mul(4);
    let scan = Scan { pieces: Vec::with_capacity(cap), joined: BTreeMap::new(), fixed };
    let mut scanner = Scanner { src, lines, line: 0, at: 0, around: Around::Code, scan };
    while scanner.line < scanner.lines.len() {
        scanner.line();
    }
    scanner.scan
}

/// Only the continued-token map, skipping the scan when `src` has no
/// continuation lines.
pub fn joined(src: &[u8]) -> BTreeMap<usize, Vec<u8>> {
    if !has_continuation(src) {
        return BTreeMap::new();
    }
    scan(src).joined
}

fn is_literal_prefix(word: &[u8]) -> bool {
    matches!(word.len(), 1 | 2)
        && (word.eq_ignore_ascii_case(b"X")
            || word.eq_ignore_ascii_case(b"N")
            || word.eq_ignore_ascii_case(b"NX")
            || word.eq_ignore_ascii_case(b"B")
            || word.eq_ignore_ascii_case(b"BX")
            || word.eq_ignore_ascii_case(b"G")
            || word.eq_ignore_ascii_case(b"H")
            || word.eq_ignore_ascii_case(b"U")
            || word.eq_ignore_ascii_case(b"Z"))
}

pub fn is_letter(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'$' | b'#' | b'@') || byte >= 0x80
}

/// The end of the word at `at`. `:A:` in one is replaced by a `COPY`.
fn word_end(line: &[u8], mut at: usize, placed: bool) -> usize {
    loop {
        while line.get(at).is_some_and(|byte| is_letter(*byte)) {
            at += 1;
        }
        let rest = line.get(at..).unwrap_or_default();
        let inner = rest.iter().skip(1).position(|byte| !is_letter(*byte)).unwrap_or(0);
        if !placed || rest.first() != Some(&b':') || inner == 0 || rest.get(inner + 1) != Some(&b':') {
            return at;
        }
        at += inner + 2;
    }
}

fn digits(line: &[u8], mut at: usize) -> usize {
    while line.get(at).is_some_and(u8::is_ascii_digit) {
        at += 1;
    }
    at
}

/// The end of the number at `at`: `1`, `1.5`, `.5E-3`, `1,5`.
fn number_end(line: &[u8], at: usize) -> usize {
    let mut end = digits(line, at);
    if matches!(line.get(end), Some(b'.' | b',')) {
        let after = digits(line, end + 1);
        if after > end + 1 {
            end = after;
        }
    }
    if matches!(line.get(end), Some(b'E' | b'e')) {
        let sign = usize::from(matches!(line.get(end + 1), Some(b'+' | b'-')));
        let after = digits(line, end + 1 + sign);
        if after > end + 1 + sign {
            end = after;
        }
    }
    end
}

/// Continues a numeric literal across a `-` continuation line, including a
/// split decimal point (e.g. `999` / `- .` / `- 777`) or exponent.
fn number_cont_end(code: &[u8], at: usize, prev: &[u8]) -> usize {
    let has_dot = prev.contains(&b'.');
    let has_exp = prev.iter().any(|b| matches!(b, b'E' | b'e'));
    let mut end = at;
    if !has_dot && !has_exp && code.get(end) == Some(&b'.') {
        let after = end + 1;
        if code.get(after).is_some_and(u8::is_ascii_digit) || code[after..].iter().all(u8::is_ascii_whitespace) {
            end = digits(code, after);
        } else {
            return at;
        }
    } else if code.get(end).is_some_and(u8::is_ascii_digit) {
        end = digits(code, end);
        if !has_dot && !has_exp && matches!(code.get(end), Some(b'.' | b',')) {
            let after = digits(code, end + 1);
            if after > end + 1 {
                end = after;
            }
        }
    } else if has_exp || !matches!(code.get(end), Some(b'E' | b'e')) {
        return at;
    }
    if !has_exp && matches!(code.get(end), Some(b'E' | b'e')) {
        let sign = usize::from(matches!(code.get(end + 1), Some(b'+' | b'-')));
        let after = digits(code, end + 1 + sign);
        if after > end + 1 + sign {
            end = after;
        }
    }
    end
}

fn is_number_text(text: &[u8]) -> bool {
    let mut i = usize::from(matches!(text.first(), Some(b'+' | b'-')));
    let mut saw_digit = false;
    let mut saw_dot = false;
    while i < text.len() {
        match text[i] {
            b'0'..=b'9' => saw_digit = true,
            b'.' if !saw_dot => saw_dot = true,
            b'E' | b'e' if saw_digit => {
                i += 1;
                if matches!(text.get(i), Some(b'+' | b'-')) {
                    i += 1;
                }
                return i < text.len() && text[i..].iter().all(u8::is_ascii_digit);
            }
            _ => return false,
        }
        i += 1;
    }
    saw_digit
}

/// The end of the picture at `at`, `X(10).99.`: all up to a blank, without the
/// period of the sentence.
fn picture_end(line: &[u8], at: usize) -> usize {
    let length = line[at..].iter().position(|byte| byte.is_ascii_whitespace()).unwrap_or(line.len() - at);
    let mut end = at + length;
    while end > at + 1 && matches!(line[end - 1], b'.' | b',' | b';') {
        end -= 1;
    }
    end
}

impl Scanner<'_> {
    fn push(&mut self, start: usize, end: usize, sort: Sort) {
        let line = self.lines[self.line];
        let first = self.scan.pieces.last().is_none_or(|last| last.end <= line.start);
        let margin = start.saturating_sub(line.from);
        let (word, group) = match known(&self.src[start..end]).filter(|_| sort == Sort::Word) {
            Some((word, group)) => (word, Some(group)),
            None => ("", None),
        };
        self.around = match (self.around, word, sort) {
            (Around::Exec, "SQL" | "SQLIMS", _) => Around::Sql,
            (Around::Exec, ..) => Around::Cics,
            (_, "END-EXEC", _) => Around::Code,
            (around @ (Around::Sql | Around::Cics), ..) => around,
            (_, "EXEC" | "EXECUTE", _) => Around::Exec,
            (_, "PIC" | "PICTURE", _) | (Around::Picture, "IS", _) => Around::Picture,
            (_, "COPY" | "REPLACE", _) => Around::Copy,
            (Around::Copy, _, Sort::Period) | (Around::Picture, ..) => Around::Code,
            (around, ..) => around,
        };
        self.scan.pieces.push(Piece { start, end, sort, word, group, first, margin });
        self.at = end;
    }

    /// The next line that holds code.
    fn following(&self) -> Option<usize> {
        (self.line + 1..self.lines.len()).find(|line| self.lines[*line].kind != Kind::Skipped)
    }

    fn line(&mut self) {
        let line = self.lines[self.line];
        if line.kind == Kind::Skipped {
            self.line += 1;
            return;
        }
        self.at = self.at.max(line.from);
        if line.kind == Kind::Continued && self.at == line.from {
            self.go_on(line);
        }
        let at = self.line;
        while self.line == at && self.at < line.to {
            self.piece(line);
        }
        if self.line == at {
            self.line += 1;
        }
    }

    /// `-   REST`: the rest of the last word or number of the line before.
    fn go_on(&mut self, line: Line) {
        let code = &self.src[..line.to];
        let at = line.from + code[line.from..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        let Some(last) = self.scan.pieces.last_mut() else { return };
        let end = match last.sort {
            Sort::Word => word_end(code, at, true),
            Sort::Number => {
                let prev = self.scan.joined.get(&last.start).map_or(&self.src[last.start..last.end], Vec::as_slice);
                let num = number_cont_end(code, at, prev);
                if num > at { num } else { word_end(code, at, true) }
            }
            Sort::Picture => picture_end(code, at),
            _ => return,
        };
        if end <= at {
            return;
        }
        let text = self.scan.joined.entry(last.start).or_insert_with(|| self.src[last.start..last.end].to_vec());
        text.extend(&code[at..end]);
        last.end = end;
        last.sort = match last.sort {
            Sort::Picture => Sort::Picture,
            _ if is_number_text(text) => Sort::Number,
            _ => Sort::Word,
        };
        let word = known(text).filter(|_| last.sort == Sort::Word);
        (last.word, last.group) = (word.map_or("", |word| word.0), word.map(|word| word.1));
        self.at = end;
    }

    fn piece(&mut self, line: Line) {
        let (at, code) = (self.at, &self.src[..line.to]);
        let next = code.get(at + 1).copied().unwrap_or(b' ');
        let sql = self.around == Around::Sql;
        match code[at] {
            byte if byte.is_ascii_whitespace() || byte.is_ascii_control() || matches!(byte, b',' | b';') => self.at += 1,
            b'*' if next == b'>' => self.at = line.to,
            b'-' if sql && next == b'-' => self.at = line.to,
            _ if self.around == Around::Picture && !self.is_word(code, at, b"IS") => self.push(at, picture_end(code, at), Sort::Picture),
            b'"' | b'\'' => self.text(at, at),
            b'=' if next == b'=' && self.around == Around::Copy => self.pseudo(at),
            b'.' if next.is_ascii_digit() => self.push(at, number_end(code, at), Sort::Number),
            b'.' if sql && !next.is_ascii_whitespace() => self.push(at, at + 1, Sort::Mark),
            b'.' => self.push(at, at + 1, Sort::Period),
            b'(' => self.push(at, at + 1, Sort::Open),
            b')' => self.push(at, at + 1, Sort::Close),
            b':' if next != b':' && word_end(code, at, !sql) == at => self.push(at, at + 1, Sort::Colon),
            b'[' | b']' | b'{' | b'}' | b'\\' | b'`' | b'~' | b'?' => self.push(at, at + 1, Sort::Stray),
            byte if (is_letter(byte) && byte != b'-') || (byte == b':' && word_end(code, at, !sql) > at) => self.word(code),
            byte => {
                let double = matches!((byte, next), (b'*', b'*') | (b'<', b'=' | b'>') | (b'>', b'=') | (b':', b':') | (b'|', b'|'));
                self.push(at, at + 1 + usize::from(double), Sort::Mark);
            }
        }
    }

    fn is_word(&self, code: &[u8], at: usize, word: &[u8]) -> bool {
        code[at..word_end(code, at, false)].eq_ignore_ascii_case(word)
    }

    fn word(&mut self, code: &[u8]) {
        let (at, placed) = (self.at, self.around != Around::Sql);
        let end = word_end(code, at, placed);
        let number = number_end(code, at);
        if code[at].is_ascii_digit() && number >= end {
            return self.push(at, number, Sort::Number);
        }
        // `X"0D"`, `N'a'`
        let is_prefix = matches!(code.get(end), Some(b'"' | b'\'')) && is_literal_prefix(&code[at..end]);
        if is_prefix {
            return self.text(at, end);
        }
        // The dash after a word is a sign if nothing follows it.
        let end = if end > at + 1 && code[end - 1] == b'-' && !matches!(code.get(end), Some(b'(' | b':')) { end - 1 } else { end };
        self.push(at, end, Sort::Word);
    }

    /// The text that starts at `start` with the quote at `open`. It goes on
    /// where a line that goes on with it has its next quote.
    fn text(&mut self, start: usize, open: usize) {
        let quote = self.src[open];
        let (opened, mut index, mut at) = (self.line, self.line, open + 1);
        loop {
            let line = self.lines[index];
            let closing = |mut at: usize, to: usize| loop {
                at += self.src.get(at..to)?.iter().position(|byte| *byte == quote)? + 1;
                if at >= to || self.src[at] != quote {
                    return Some(at);
                }
                at += 1;
            };
            let found = closing(at, line.to);
            self.line = index;
            let next = self.following().map(|next| (next, self.lines[next])).filter(|next| next.1.kind == Kind::Continued);
            // A quote that ends the line and two that start the next are what
            // two quotes in one line are: a quote in the text.
            let marks = 1 + usize::from(found.is_some());
            let goes_on = next.and_then(|(next, line)| {
                let from = line.from + self.src[line.from..line.to].iter().position(|byte| !byte.is_ascii_whitespace())?;
                self.src[from..line.to].iter().take(marks).all(|byte| *byte == quote).then_some((next, from + marks))
            });
            match (found, goes_on) {
                (Some(end), next) if end < line.to || next.is_none() => return self.finish(start, end, Sort::Text),
                (_, Some((next, from))) => (index, at) = (next, from),
                (_, None) => {
                    // Embedded SQL and CICS are foreign code: a quote that does
                    // not close is no reason to swallow the COBOL delimiters
                    // that follow it. Keep the quote as a mark on its own.
                    if matches!(self.around, Around::Sql | Around::Cics) {
                        self.line = opened;
                        return self.push(start, open + 1, Sort::Mark);
                    }
                    let end = line.start + self.src[line.start..line.to].trim_ascii_end().len();
                    return match closing(at, line.end) {
                        Some(end) => self.finish(start, end, Sort::Text),
                        None => self.finish(start, end.max(at), Sort::Broken),
                    };
                }
            }
        }
    }

    /// Ends a piece that may have started in a line before.
    fn finish(&mut self, start: usize, end: usize, sort: Sort) {
        let line = self.line;
        self.line = self.lines[..=line].partition_point(|line| line.start <= start) - 1;
        self.push(start, end, sort);
        self.line = line;
        self.at = end;
        // `line` reads on with the rest of the line it ends in.
        if end >= self.lines[line].to {
            self.line += 1;
        }
    }

    /// `==a b==`, over any number of lines.
    fn pseudo(&mut self, start: usize) {
        let (mut index, mut at) = (self.line, start + 2);
        loop {
            let line = self.lines[index];
            if line.kind != Kind::Skipped {
                let from = at.max(line.from);
                if let Some(length) = self.src.get(from..line.to).and_then(|code| code.windows(2).position(|two| two == b"==")) {
                    self.line = index;
                    // `====` holds nothing.
                    return self.finish(start, from + length + 2, Sort::Pseudo);
                }
            }
            index += 1;
            at = 0;
            if index == self.lines.len() {
                return self.push(start, start + 2, Sort::Mark);
            }
        }
    }
}
