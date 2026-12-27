//! Where the words, numbers, operators, strings and comments of MATLAB and
//! Octave end, and which brackets belong together. Std only.
//!
//! None of this can be told from the bytes at one place. `'` closes a value or
//! opens a text, a blank separates two elements in `[a -b]` and nothing in
//! `(a -b)`, a line break ends a statement, a row or nothing, and `hold on` is a
//! call whose argument is the rest of the line. So the file is cut in one pass
//! that knows the brackets around it and whether a value stands before it.

/// What an operator between two values does, from the loosest to the tightest:
/// the precedence of the Octave manual. `^` holds tighter than what stands
/// before a value, all others hold looser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Either,
    Both,
    Or,
    And,
    Compare,
    Range,
    Plus,
    Times,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    /// Also the rest of a line that goes on in the next one.
    Comment,
    /// The end of a statement, or of a row of a matrix.
    Newline,
    /// The blank between two elements of a matrix.
    Space,
    Word,
    /// A reserved word where it is one.
    Keyword,
    /// The `end` of `a(end)`.
    Last,
    Number,
    Text,
    /// Text that never closes.
    Broken,
    /// What follows the name in `hold on`.
    Argument,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// A file cut into tokens.
pub struct Scan {
    /// The tokens that mean something.
    pub code: Vec<Raw>,
    /// The blanks and the comments.
    pub gaps: Vec<Raw>,
    /// The index of the bracket that each bracket in `code` belongs to. What
    /// belongs to nothing is its own.
    pub mates: Vec<usize>,
}

const OPERATORS: &[&[u8]] = &[
    b".**", b".*=", b"./=", b".\\=", b".^=", b"==", b"~=", b"!=", b"<=", b">=", b"&&", b"||", b"++", b"--", b"+=", b"-=", b"*=", b"/=",
    b"\\=", b"^=", b"|=", b"&=", b".*", b"./", b".\\", b".^", b".'", b"**",
];

/// The level of an operator that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"|" => Level::Or,
        b"&" => Level::And,
        b"==" | b"~=" | b"!=" | b"<" | b">" | b"<=" | b">=" => Level::Compare,
        b":" => Level::Range,
        b"+" | b"-" | b"++" | b"--" => Level::Plus,
        b"*" | b"/" | b"\\" | b".*" | b"./" | b".\\" => Level::Times,
        b"^" | b".^" | b"**" | b".**" => Level::Power,
        _ => return None,
    })
}

/// The words that are no names, except after a dot.
pub fn is_reserved(word: &[u8]) -> bool {
    matches!(
        word,
        b"break" | b"case" | b"catch" | b"classdef" | b"continue" | b"do" | b"else" | b"elseif" | b"for" | b"function" | b"global" | b"if"
            | b"otherwise" | b"parfor" | b"persistent" | b"return" | b"spmd" | b"switch" | b"try" | b"until" | b"unwind_protect"
            | b"unwind_protect_cleanup" | b"while"
    ) || is_end(word)
}

/// `end`, `endif`, `end_try_catch`
pub fn is_end(word: &[u8]) -> bool {
    matches!(
        word,
        b"end" | b"end_try_catch" | b"end_unwind_protect" | b"endarguments" | b"endclassdef" | b"endenumeration" | b"endevents" | b"endfor"
            | b"endfunction" | b"endif" | b"endmethods" | b"endparfor" | b"endproperties" | b"endspmd" | b"endswitch" | b"endwhile"
    )
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

/// Blank without ending the line.
fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c | 0x00)
}

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    let start = start.min(src.len());
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

fn line_end(src: &[u8], start: usize) -> usize {
    past(src, start, |byte| byte != b'\n')
}

/// The end of the text whose quote is at `start`, if it closes in its line. A
/// quote written twice is part of it. With `escapes` a `\` hides what follows.
fn closing(src: &[u8], start: usize, escapes: bool) -> Option<usize> {
    let quote = at(src, start);
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' if escapes && src[end..].starts_with(b"\\\r\n") => end += 3,
            b'\\' if escapes => end += 2,
            b'\n' => return None,
            byte if byte == quote && at(src, end + 1) == quote => end += 2,
            byte if byte == quote => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// Octave reads `"\""` as one quote and MATLAB reads `"\"` as one `\`.
fn quoted(src: &[u8], start: usize) -> Option<usize> {
    let escaped = (at(src, start) == b'"').then(|| closing(src, start, true)).flatten();
    escaped.or_else(|| closing(src, start, false))
}

/// `3.5e-3`, `.5`, `0x1F`, `2i`. The dot of `1./a` and of `1...` belongs to no
/// number.
fn number_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    if at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X' | b'b' | b'B') {
        return past(src, start, in_word);
    }
    let mut dotted = false;
    loop {
        end = past(src, end, in_word);
        match at(src, end) {
            b'-' | b'+' if end > start && matches!(src[end - 1], b'e' | b'E' | b'd' | b'D') && at(src, end + 1).is_ascii_digit() => end += 1,
            b'.' if !dotted && !matches!(at(src, end + 1), b'*' | b'/' | b'\\' | b'^' | b'\'' | b'.') => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// The end of the comment at `start`. `%{` and `%}` alone on their lines hold a
/// comment of many lines, which may hold others.
fn comment_end(src: &[u8], start: usize) -> usize {
    // What stands alone on the line around `at`: `{` or `}` after the mark.
    let mark = |line: usize| {
        let first = past(src, line, is_blank);
        let alone = matches!(at(src, first), b'%' | b'#') && past(src, first + 2, is_blank) == line_end(src, first);
        if alone { at(src, first + 1) } else { 0 }
    };
    let line = src[..start].iter().rposition(|byte| *byte == b'\n').map_or(0, |newline| newline + 1);
    let mut end = line_end(src, start);
    if mark(line) != b'{' || past(src, line, is_blank) != start {
        return end;
    }
    let mut depth = 1;
    while depth > 0 && end < src.len() {
        match mark(end + 1) {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        end = line_end(src, end + 1);
    }
    end
}
