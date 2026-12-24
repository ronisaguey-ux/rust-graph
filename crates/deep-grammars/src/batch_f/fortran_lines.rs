//! Fortran's lines: what is a comment, what continues, and where a statement
//! starts, in fixed and in free form alike.
//!
//! The two forms share one reader because a file does not say which it is and
//! the rules hardly collide: a mark in column 6 behind five blanks continues a
//! fixed-form line, and a letter there is free-form code; a trailing `&`
//! continues a free-form line; `C` in column 1 is a comment unless it starts a
//! word that a statement starts with.
//!
//! Every function takes the whole source and a byte offset.

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\x0c')
}

pub fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
}

/// The length of the word at `start`, 0 when none starts there.
pub fn word_len(src: &[u8], start: usize) -> usize {
    if !(at(src, start).is_ascii_alphabetic() || at(src, start) == b'_') {
        return 0;
    }
    src[start..].iter().take_while(|byte| is_word(**byte)).count()
}

/// The word at `start` in upper case, empty when none starts there.
pub fn word(src: &[u8], start: usize) -> Vec<u8> {
    src[start.min(src.len())..][..word_len(src, start)].to_ascii_uppercase()
}

/// The end of the line `start` is on: its line break, or the end of the file.
fn line_end(src: &[u8], start: usize) -> usize {
    src[start.min(src.len())..].iter().position(|byte| *byte == b'\n').map_or(src.len(), |width| start + width)
}

/// The statements that start with a `c`: at column 1 they are free-form code.
const C_WORDS: &[&[u8]] = &[
    b"CALL", b"CASE", b"CHARACTER", b"CLASS", b"CLOSE", b"COMMON", b"COMPLEX", b"CONTAINS", b"CONTINUE", b"CYCLE",
];

/// True when the line that starts at `line` is a comment by its first column.
/// `#` is a preprocessor directive, which is not Fortran either.
pub fn comment_line(src: &[u8], line: usize) -> bool {
    match at(src, line) {
        b'*' | b'!' | b'#' => true,
        first @ (b'c' | b'C') => {
            let name = word(src, line);
            if C_WORDS.contains(&&name[..]) {
                return false;
            }
            // `count = 0` in column 1 is a statement; `C     N = 0` and
            // `CDIR$ IVDEP` are not, and neither is `CWRITE( 6, * )`.
            let mut next = line + name.len();
            while blank(at(src, next)) {
                next += 1;
            }
            !(first == b'c' && name.len() > 1 && matches!(at(src, next), b'=' | b'(' | b'%'))
        }
        _ => false,
    }
}

/// The width of a fixed-form continuation prefix on the line at `line`, 0 when
/// the line does not continue the one before by its columns.
pub fn continuation(src: &[u8], line: usize) -> usize {
    let mark = |byte: u8| !byte.is_ascii_alphabetic() && !matches!(byte, 0 | b' ' | b'\t' | b'\r' | b'\n' | b'0' | b'!');
    if at(src, line) == b'\t' && at(src, line + 1).is_ascii_digit() && at(src, line + 1) != b'0' {
        return 2;
    }
    if (0..5).all(|column| at(src, line + column) == b' ') && mark(at(src, line + 5)) {
        return 6;
    }
    0
}

/// The first line at or after `line` that holds code, `None` at the end.
fn code_line(src: &[u8], mut line: usize) -> Option<usize> {
    while line < src.len() {
        let mut first = line;
        while blank(at(src, first)) {
            first += 1;
        }
        if first < src.len() && !matches!(at(src, first), b'\n' | b'!') && !comment_line(src, line) {
            return Some(line);
        }
        line = line_end(src, first) + 1;
    }
    None
}

/// Where the statement goes on after the line break at `newline`, when the next
/// line of code is a fixed-form continuation.
pub fn joined(src: &[u8], newline: usize) -> Option<usize> {
    let line = code_line(src, newline + 1)?;
    match continuation(src, line) {
        0 => None,
        width => Some(line + width),
    }
}

/// True when a line of code follows the line break at `newline`.
pub fn code_follows(src: &[u8], newline: usize) -> bool {
    code_line(src, newline + 1).is_some()
}

/// Where the statement goes on after a trailing `&` at `mark`, or `None` when
/// something other than a comment follows the `&` on its line.
pub fn resumed(src: &[u8], mark: usize) -> Option<usize> {
    let mut next = mark + 1;
    while blank(at(src, next)) {
        next += 1;
    }
    if next < src.len() && !matches!(at(src, next), b'\n' | b'!') {
        return None;
    }
    let Some(line) = code_line(src, line_end(src, next) + 1) else { return Some(src.len()) };
    let mut code = line + continuation(src, line);
    while blank(at(src, code)) {
        code += 1;
    }
    Some(if at(src, code) == b'&' { code + 1 } else { code })
}

/// One past the closing quote of the string that opens at `open`. A quote is
/// written twice to stand for itself and a backslash is an ordinary byte. The
/// literal may run on over a continued line; `Err` holds where it stops when
/// it never closes.
pub fn string_end(src: &[u8], open: usize) -> Result<usize, usize> {
    let quote = at(src, open);
    let mut next = open + 1;
    while next < src.len() {
        match at(src, next) {
            b'\n' => match joined(src, next) {
                Some(code) => next = code,
                None => return Err(next),
            },
            b'&' if ends_line(src, next + 1) => match resumed(src, next) {
                Some(code) => next = code,
                None => return Err(next),
            },
            byte if byte == quote && at(src, next + 1) == quote => next += 2,
            byte if byte == quote => return Ok(next + 1),
            _ => next += 1,
        }
    }
    Err(src.len())
}

fn ends_line(src: &[u8], mut start: usize) -> bool {
    while blank(at(src, start)) {
        start += 1;
    }
    start >= src.len() || at(src, start) == b'\n'
}

/// The dotted word at `start` (`.AND.`, `. and .`): its width and its letters in
/// upper case.
pub fn dotted(src: &[u8], start: usize) -> Option<(usize, Vec<u8>)> {
    let blanks = |mut next: usize| {
        while blank(at(src, next)) {
            next += 1;
        }
        next
    };
    let first = blanks(start + 1);
    let mut next = first;
    while at(src, next).is_ascii_alphabetic() {
        next += 1;
    }
    let close = blanks(next);
    (next > first && at(src, close) == b'.').then(|| (close + 1 - start, src[first..next].to_ascii_uppercase()))
}

/// The length of the number at `start`: digits, a fraction, an exponent under
/// `E`, `D` or `Q`, and a kind (`1.0_wp`). The point of `1.EQ.2` belongs to
/// the operator.
pub fn number_len(src: &[u8], start: usize) -> usize {
    let digits = |mut next: usize| {
        while at(src, next).is_ascii_digit() {
            next += 1;
        }
        next
    };
    let mut next = digits(start);
    if at(src, next) == b'.' {
        let mut letter = next + 1;
        while at(src, letter).is_ascii_alphabetic() {
            letter += 1;
        }
        if letter == next + 1 || at(src, letter) != b'.' {
            next = digits(next + 1);
        }
    }
    if matches!(at(src, next).to_ascii_uppercase(), b'E' | b'D' | b'Q') {
        let sign = usize::from(matches!(at(src, next + 1), b'+' | b'-'));
        if at(src, next + 1 + sign).is_ascii_digit() {
            next = digits(next + 1 + sign);
        }
    }
    if at(src, next) == b'_' && is_word(at(src, next + 1)) {
        next += 1;
        while is_word(at(src, next)) {
            next += 1;
        }
    }
    next - start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_one_c_is_a_comment_unless_a_statement_starts_there() {
        for line in ["C     N = 0", "c comment", "CDIR$ IVDEP", "* text", "#include 'x.h'", "CWRITE( 6, * ) X", "c"] {
            assert!(comment_line(line.as_bytes(), 0), "{line}");
        }
        for line in ["call f(x)", "contains", "count = 0", "cache(i) = 1", "real x", "      N = 0"] {
            assert!(!comment_line(line.as_bytes(), 0), "{line}");
        }
    }

    #[test]
    fn a_number_keeps_its_exponent_and_leaves_the_operator() {
        for (text, width) in [("1.EQ.2", 1), ("2.D0", 4), ("1.0E-3)", 6), ("1.+X", 2), ("1.0_wp*x", 6), ("3*X", 1), (".5", 2)] {
            assert_eq!(number_len(text.as_bytes(), 0), width, "{text}");
        }
    }

    #[test]
    fn a_string_doubles_its_quote_and_runs_over_a_continued_line() {
        assert_eq!(string_end(b"'it''s' ", 0), Ok(7));
        assert_eq!(string_end(b"'\\' ", 0), Ok(3));
        assert_eq!(string_end(b"'ab\n     $cd' ", 0), Ok(13));
        assert_eq!(string_end(b"'ab &\n  & cd' ", 0), Ok(13));
        assert_eq!(string_end(b"'ab\n", 0), Err(3));
    }
}
