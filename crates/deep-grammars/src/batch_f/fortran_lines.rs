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

/// Stack-buffered uppercase word so the lexer allocates nothing per token.
pub struct UpperWord {
    buf: [u8; 20],
    full_len: usize,
}

impl UpperWord {
    #[inline]
    pub fn len(&self) -> usize {
        self.full_len
    }

    #[inline]
    pub fn as_upper(&self) -> &[u8] {
        if self.full_len <= self.buf.len() {
            &self.buf[..self.full_len]
        } else {
            b""
        }
    }
}

/// Stack-buffered uppercase dotted operator name (e.g. `AND`, `TRUE`).
pub struct DottedWord {
    buf: [u8; 16],
    len: usize,
}

impl std::ops::Deref for DottedWord {
    type Target = [u8];

    #[inline]
    fn deref(&self) -> &[u8] {
        &self.buf[..self.len]
    }
}

/// The word at `start` in upper case, empty when none starts there.
pub fn word(src: &[u8], start: usize) -> UpperWord {
    let full_len = word_len(src, start);
    let mut buf = [0u8; 20];
    if full_len > 0 && full_len <= buf.len() {
        let slice = &src[start..start + full_len];
        for (dst, &byte) in buf[..full_len].iter_mut().zip(slice) {
            *dst = byte.to_ascii_uppercase();
        }
    }
    UpperWord { buf, full_len }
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
            if !is_word(at(src, line + 1)) {
                return true;
            }
            let len = word_len(src, line);
            let raw = &src[line..line + len];
            if C_WORDS.iter().any(|w| raw.eq_ignore_ascii_case(w)) {
                return false;
            }
            // `count = 0` in column 1 is a statement; `C     N = 0` and
            // `CDIR$ IVDEP` are not, and neither is `CWRITE( 6, * )`.
            let mut next = line + len;
            while blank(at(src, next)) {
                next += 1;
            }
            !(first == b'c' && len > 1 && matches!(at(src, next), b'=' | b'(' | b'%'))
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

/// The next byte of the statement at or after `start`, past blanks and
/// continued lines. It rests on the line break, `!` or `;` that ends it.
pub fn next_code(src: &[u8], mut start: usize) -> usize {
    loop {
        match at(src, start) {
            byte if blank(byte) => start += 1,
            b'\n' => match joined(src, start) {
                Some(next) => start = next,
                None => return start,
            },
            b'!' => match joined(src, line_end(src, start)) {
                Some(next) => start = next,
                None => return start,
            },
            b'&' => match resumed(src, start) {
                Some(next) => start = next,
                None => return start,
            },
            _ => return start.min(src.len()),
        }
    }
}

/// True when the statement ends at `start`.
pub fn ends(src: &[u8], start: usize) -> bool {
    let next = next_code(src, start);
    next >= src.len() || matches!(at(src, next), b'\n' | b'!' | b';')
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

/// Walks the statement from `start`, handing `visit` each byte that is not in a
/// string with its depth in brackets, until it returns true or the statement
/// ends. Returns where it stopped.
fn walk(src: &[u8], start: usize, mut visit: impl FnMut(usize, u8, usize) -> bool) -> Option<usize> {
    let mut depth = 0usize;
    let mut next = next_code(src, start);
    while next < src.len() {
        let byte = at(src, next);
        match byte {
            b'\n' | b'!' | b';' => return None,
            b')' | b']' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if visit(next, byte, depth) {
            return Some(next);
        }
        match byte {
            b'(' | b'[' => depth += 1,
            b'"' | b'\'' => {
                next = next_code(src, string_end(src, next).ok()?);
                continue;
            }
            _ => {}
        }
        next = next_code(src, next + 1);
    }
    None
}

/// The bracket that closes the one at `open`.
pub fn closing(src: &[u8], open: usize) -> Option<usize> {
    walk(src, open, |_, byte, depth| depth == 0 && matches!(byte, b')' | b']'))
}

/// True when `::` stands outside brackets later in the statement: what comes
/// before it declares.
pub fn declares(src: &[u8], start: usize) -> bool {
    let mut found = false;
    walk(src, start, |next, byte, depth| {
        found = depth == 0 && byte == b':' && at(src, next + 1) == b':';
        found || depth == 0 && byte == b'='
    });
    found
}

/// True when the name that ends at `end` is what the statement assigns to:
/// `IF = 1`, `DATA( I ) = 0`, `TYPE%X = Y`. No keyword is written so.
pub fn assigned(src: &[u8], end: usize) -> bool {
    let mut next = next_code(src, end);
    while at(src, next) == b'(' {
        let Some(close) = closing(src, next) else { return false };
        next = next_code(src, close + 1);
    }
    at(src, next) == b'%' || at(src, next) == b'=' && at(src, next + 1) != b'='
}

/// Where the statement that holds `start` begins, past its label.
pub fn statement_start(src: &[u8], start: usize) -> usize {
    let line_of = |index: usize| src[..index].iter().rposition(|byte| *byte == b'\n').map_or(0, |found| found + 1);
    let mut line = line_of(start.min(src.len()));
    let mut above = line;
    while above > 0 {
        let previous = line_of(above - 1);
        if code_line(src, previous) == Some(previous) {
            if !continues_into(src, previous, line) {
                break;
            }
            line = previous;
        }
        above = previous;
    }
    let mut first = next_code(src, line + continuation(src, line));
    walk(src, first, |next, byte, _| {
        if byte == b';' && next < start {
            first = next + 1;
        }
        next >= start
    });
    while at(src, first).is_ascii_digit() || blank(at(src, first)) {
        first += 1;
    }
    first
}

/// True when the statement on the line at `above` runs into the line at `line`.
fn continues_into(src: &[u8], above: usize, line: usize) -> bool {
    if continuation(src, line) > 0 {
        return true;
    }
    let mut next = above;
    while next < line {
        match at(src, next) {
            b'\n' | b'!' => return false,
            b'&' if resumed(src, next).is_some() => return true,
            b'"' | b'\'' => match string_end(src, next) {
                Ok(end) => next = end,
                Err(_) => return false,
            },
            _ => next += 1,
        }
    }
    true
}

/// True when the closing parenthesis just before `start` ends the condition of
/// an `IF`, `WHERE` or `FORALL`, so a statement of its own starts here.
pub fn after_condition(src: &[u8], start: usize) -> bool {
    let first = statement_start(src, start);
    let len = word_len(src, first);
    let raw = &src[first..first + len];
    if !(raw.eq_ignore_ascii_case(b"IF") || raw.eq_ignore_ascii_case(b"WHERE") || raw.eq_ignore_ascii_case(b"FORALL")) {
        return false;
    }
    let open = next_code(src, first + len);
    at(src, open) == b'(' && closing(src, open).is_some_and(|close| next_code(src, close + 1) == start)
}

/// The dotted word at `start` (`.AND.`, `. and .`): its width and its letters in
/// upper case.
pub fn dotted(src: &[u8], start: usize) -> Option<(usize, DottedWord)> {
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
    if !(next > first && at(src, close) == b'.') {
        return None;
    }
    let mut buf = [0u8; 16];
    let raw = &src[first..next];
    let len = if raw.len() <= buf.len() {
        for (dst, &byte) in buf[..raw.len()].iter_mut().zip(raw) {
            *dst = byte.to_ascii_uppercase();
        }
        raw.len()
    } else {
        0
    };
    Some((close + 1 - start, DottedWord { buf, len }))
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

/// The type words that may stand in front of `FUNCTION`.
pub fn type_word(name: &[u8]) -> bool {
    matches!(
        name,
        b"INTEGER" | b"REAL" | b"DOUBLE" | b"DOUBLEPRECISION" | b"CHARACTER" | b"LOGICAL" | b"COMPLEX" | b"TYPE" | b"CLASS"
    )
}

/// `PURE REAL( WP ) FUNCTION F( X )`: where the words in front of `FUNCTION` or
/// `SUBROUTINE` end, `None` when the statement at `start` defines no procedure
/// or has nothing in front of the word.
pub fn procedure_prefix(src: &[u8], start: usize) -> Option<usize> {
    let mut next = start;
    let mut end = start;
    loop {
        let name = word(src, next);
        let mut after = next + name.len();
        match name.as_upper() {
            b"FUNCTION" | b"SUBROUTINE" => {
                let named = word_len(src, next_code(src, after)) > 0;
                return (next > start && named).then_some(end);
            }
            b"PURE" | b"IMPURE" | b"ELEMENTAL" | b"RECURSIVE" | b"MODULE" => {}
            kind if type_word(kind) => {
                if kind == b"DOUBLE" {
                    let second = next_code(src, after);
                    if !matches!(word(src, second).as_upper(), b"PRECISION" | b"COMPLEX") {
                        return None;
                    }
                    after = second + word_len(src, second);
                }
                let mut length = next_code(src, after);
                if at(src, length) == b'*' {
                    length = next_code(src, length + 1);
                    while at(src, length).is_ascii_digit() {
                        length += 1;
                        after = length;
                    }
                    length = next_code(src, length);
                }
                if at(src, length) == b'(' {
                    after = closing(src, length)? + 1;
                }
            }
            _ => return None,
        }
        end = after;
        next = next_code(src, after);
    }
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
    fn a_statement_starts_above_its_continuations() {
        let src = b"      Y = 1\n   10 IF( A .AND.\nC     note\n     $    B ) CALL F\n";
        let call = src.windows(4).position(|text| text == b"CALL").unwrap();
        assert_eq!(&src[statement_start(src, call)..][..2], b"IF");
        assert!(after_condition(src, call));
        let src = b"x = 1\nif (a .and. & ! why\n   b) call f\n";
        let call = src.windows(4).position(|text| text == b"call").unwrap();
        assert!(after_condition(src, call));
        let src = b"      IF( A ) WRITE( *, * ) DATA\n";
        let data = src.windows(4).position(|text| text == b"DATA").unwrap();
        assert!(!after_condition(src, data));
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

    #[test]
    fn what_stands_before_function_is_its_prefix() {
        let prefix = |text: &str| procedure_prefix(text.as_bytes(), 0).map(|end| text[..end].to_string());
        assert_eq!(prefix("COMPLEX*16 FUNCTION F( X )").as_deref(), Some("COMPLEX*16"));
        assert_eq!(prefix("pure real(kind=wp) function f(x)").as_deref(), Some("pure real(kind=wp)"));
        assert_eq!(prefix("DOUBLE PRECISION FUNCTION F( X )").as_deref(), Some("DOUBLE PRECISION"));
        assert_eq!(prefix("FUNCTION F( X )"), None);
        assert_eq!(prefix("REAL FUNCTION"), None);
        assert_eq!(prefix("REAL X, Y"), None);
    }
}
