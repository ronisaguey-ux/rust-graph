//! Where the words, numbers, comments and strings of Julia end. Stateless.

use super::julia_operators::operator;

pub fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

pub fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | 0x0c)
}

pub fn starts_word(src: &[u8], start: usize) -> bool {
    let byte = at(src, start);
    byte.is_ascii_alphabetic() || byte == b'_' || (byte >= 0x80 && operator(src, start).is_none())
}

/// One past the name at `start`. A `!` belongs to it unless it makes `!=`.
pub fn word_end(src: &[u8], mut end: usize) -> usize {
    while starts_word(src, end) || at(src, end).is_ascii_digit() || (at(src, end) == b'!' && at(src, end + 1) != b'=') {
        end += 1;
    }
    end
}

pub fn blanks_end(src: &[u8], start: usize) -> usize {
    start + src[start..].iter().take_while(|byte| is_blank(**byte)).count()
}

/// The word that follows on the same line.
pub fn next_word(src: &[u8], start: usize) -> &[u8] {
    let start = blanks_end(src, start);
    if starts_word(src, start) { &src[start..word_end(src, start)] } else { b"" }
}

/// One past the comment at `start`. `#= =#` nests.
pub fn comment_end(src: &[u8], start: usize) -> usize {
    if at(src, start + 1) != b'=' {
        return src[start..].iter().position(|byte| *byte == b'\n').map_or(src.len(), |found| start + found);
    }
    let (mut depth, mut end) = (1, start + 2);
    while depth > 0 && end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'#', b'=') => (depth, end) = (depth + 1, end + 2),
            (b'=', b'#') => (depth, end) = (depth - 1, end + 2),
            _ => end += 1,
        }
    }
    end
}

/// Where the code after `start` begins: blanks, comments and line breaks are
/// passed.
pub fn next_code(src: &[u8], mut start: usize) -> usize {
    loop {
        match at(src, start) {
            b'#' => start = comment_end(src, start),
            byte if is_blank(byte) || byte == b'\n' => start += 1,
            _ => return start,
        }
    }
}

/// `1_000`, `.5`, `1e-5`, `0x1p3`, `1f0`. A dot belongs to it only when no
/// operator or name starts there: `1:3`, `1 ./ x`, `1.f`.
pub fn number_end(src: &[u8], start: usize) -> usize {
    let run = |from: usize, accept: fn(u8) -> bool| from + src[from..].iter().take_while(|byte| accept(**byte)).count();
    let digits: fn(u8) -> bool = |byte| byte.is_ascii_digit() || byte == b'_';
    let hexadecimal: fn(u8) -> bool = |byte| byte.is_ascii_hexdigit() || byte == b'_';
    let (accept, exponents, mut end): (fn(u8) -> bool, &[u8], usize) = match (at(src, start), at(src, start + 1)) {
        (b'0', b'b' | b'o') => return run(start + 2, digits),
        (b'0', b'x') => (hexadecimal, b"p", start + 2),
        _ => (digits, b"eEf", start),
    };
    end = run(end, accept);
    let next = at(src, end + 1);
    if at(src, end) == b'.' && (accept(next) || !(starts_word(src, end + 1) || b".*/^+-=<>&|\\%!'(:".contains(&next))) {
        end = run(end + 1, accept);
    }
    if exponents.contains(&at(src, end)) {
        let power = end + 1 + usize::from(matches!(at(src, end + 1), b'+' | b'-'));
        if at(src, power).is_ascii_digit() {
            end = run(power, digits);
        }
    }
    end
}

/// `'a'`, `'\n'`, `'''`: a character is one, however many bytes write it.
pub fn character_end(src: &[u8], start: usize) -> Option<usize> {
    let first = start + if at(src, start + 1) == b'\\' { 3 } else { 2 };
    let close = src.iter().enumerate().skip(first).take(12).find(|(_, byte)| matches!(byte, b'\'' | b'\n'))?;
    (*close.1 == b'\'').then_some(close.0 + 1)
}

/// What stops the text of a string.
pub enum Stop {
    /// Its closing quote, which ends here.
    Close(usize),
    /// A `$` that puts code in it.
    Code(usize),
    End,
}

pub fn text_stop(src: &[u8], mut next: usize, quote: u8, triple: bool, code: bool) -> Stop {
    let closer = if triple { 3 } else { 1 };
    while next < src.len() {
        match src[next] {
            b'\\' => next += 2,
            b'$' if code && (at(src, next + 1) == b'(' || starts_word(src, next + 1)) => return Stop::Code(next),
            byte if byte == quote && src[next..].iter().take(closer).filter(|byte| **byte == quote).count() == closer => {
                return Stop::Close(next + closer);
            }
            _ => next += 1,
        }
    }
    Stop::End
}

pub fn is_triple(src: &[u8], start: usize) -> bool {
    at(src, start + 1) == at(src, start) && at(src, start + 2) == at(src, start)
}

/// One past `r"..."` or `raw"""..."""`, from its quote: no code inside, and
/// letters may follow. `None` when it never closes.
pub fn macro_text_end(src: &[u8], open: usize) -> Option<usize> {
    let triple = is_triple(src, open);
    match text_stop(src, open + if triple { 3 } else { 1 }, src[open], triple, false) {
        Stop::Close(end) => Some(word_end(src, end)),
        _ => None,
    }
}
