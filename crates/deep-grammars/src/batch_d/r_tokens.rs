//! Where each R token ends, for the grammar and for the lexer-side reader.
//!
//! Std only and stateless: a function of the source and an offset, so both
//! readers cut a file at the same places. What a newline means depends on the
//! bracket it stands in, which each reader knows for itself.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Newline,
    /// A `#` comment, or the prose of a notebook between its chunks.
    Comment,
    /// A name or a reserved word.
    Word,
    /// A name in backticks: never a reserved word.
    Quoted,
    Number,
    Text,
    /// A string or a quoted name that never closes: the rest of its line.
    Broken,
    Operator,
    Other,
}

/// The byte order mark an editor may leave at the start.
const MARK: &[u8] = b"\xef\xbb\xbf";

#[inline]
fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

const WORD_TABLE: [bool; 256] = {
    let mut table = [false; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = (i >= b'a' as usize && i <= b'z' as usize)
            || (i >= b'A' as usize && i <= b'Z' as usize)
            || (i >= b'0' as usize && i <= b'9' as usize)
            || i == b'.' as usize
            || i == b'_' as usize
            || i >= 0x80;
        i += 1;
    }
    table
};

#[inline]
fn is_word(byte: u8) -> bool {
    WORD_TABLE[byte as usize]
}

#[inline]
fn line_end(src: &[u8], start: usize) -> usize {
    let mut i = start;
    while i < src.len() {
        if src[i] == b'\n' {
            return i;
        }
        i += 1;
    }
    src.len()
}

/// Length of an R operator starting at `start`, longest match first, in O(1).
#[inline]
fn operator_len(src: &[u8], start: usize) -> usize {
    let b0 = at(src, start);
    let b1 = at(src, start + 1);
    match b0 {
        b'(' | b')' | b']' | b'{' | b'}' | b',' | b';' | b'+' | b'/' | b'^' | b'~' | b'?' | b'$' | b'@' | b'\\' => 1,
        b'[' => if b1 == b'[' { 2 } else { 1 },
        b'<' => match b1 {
            b'<' if at(src, start + 2) == b'-' => 3,
            b'-' | b'=' => 2,
            _ => 1,
        },
        b'-' => match b1 {
            b'>' if at(src, start + 2) == b'>' => 3,
            b'>' => 2,
            _ => 1,
        },
        b':' => match b1 {
            b':' if at(src, start + 2) == b':' => 3,
            b':' | b'=' => 2,
            _ => 1,
        },
        b'>' | b'!' => if b1 == b'=' { 2 } else { 1 },
        b'=' => if matches!(b1, b'=' | b'>') { 2 } else { 1 },
        b'&' => if b1 == b'&' { 2 } else { 1 },
        b'|' => if matches!(b1, b'|' | b'>') { 2 } else { 1 },
        b'*' => if b1 == b'*' { 2 } else { 1 },
        _ => 0,
    }
}

/// The token at `start`: what it is and where it ends.
pub fn scan(src: &[u8], start: usize) -> (Class, usize) {
    let b0 = at(src, start);
    if b0 == b'`' || start == 0 {
        if let Some(end) = prose_end(src, start) {
            return (Class::Comment, end);
        }
    }
    match b0 {
        b' ' | b'\t' | b'\r' | 0x0c => {
            let mut end = start + 1;
            while end < src.len() && matches!(src[end], b' ' | b'\t' | b'\r' | 0x0c) {
                end += 1;
            }
            (Class::Blank, end)
        }
        b'\n' => (Class::Newline, start + 1),
        b'#' => (Class::Comment, line_end(src, start)),
        b'"' | b'\'' => match quote_end(src, start) {
            Some(end) => (Class::Text, end),
            None => (Class::Broken, line_end(src, start)),
        },
        b'`' => match quote_end(src, start) {
            Some(end) => (Class::Quoted, end),
            None => (Class::Broken, line_end(src, start)),
        },
        b'r' | b'R' if raw_open(src, start).is_some() => match raw_end(src, start) {
            Some(end) => (Class::Text, end),
            // Nothing in it is code, so it runs to the end of the file.
            None => (Class::Broken, src.len()),
        },
        b'0'..=b'9' => (Class::Number, number_end(src, start)),
        b'.' if at(src, start + 1).is_ascii_digit() => (Class::Number, number_end(src, start)),
        _ if start == 0 && src.starts_with(MARK) => (Class::Blank, MARK.len()),
        byte if is_word(byte) => {
            let mut end = start + 1;
            while end < src.len() && is_word(src[end]) {
                end += 1;
            }
            (Class::Word, end)
        }
        b'%' => (Class::Operator, percent_end(src, start)),
        _ => {
            let len = operator_len(src, start);
            if len > 0 {
                (Class::Operator, start + len)
            } else {
                (Class::Other, start + 1)
            }
        }
    }
}

/// The words that are values and name nothing.
pub fn constant(word: &[u8]) -> bool {
    matches!(
        word,
        b"TRUE" | b"FALSE" | b"NULL" | b"NA" | b"Inf" | b"NaN" | b"NA_integer_" | b"NA_real_" | b"NA_character_" | b"NA_complex_"
    )
}

/// Where the code after a newline starts: blanks, comments and more newlines
/// are passed.
pub fn next_code(src: &[u8], mut start: usize) -> usize {
    let len = src.len();
    while start < len {
        match src[start] {
            b' ' | b'\t' | b'\r' | 0x0c | b'\n' => start += 1,
            b'#' => start = line_end(src, start),
            b'`' if start == 0 || src[start - 1] == b'\n' => match prose_end(src, start) {
                Some(end) => start = end,
                None => break,
            },
            0xef if start == 0 && src.starts_with(MARK) => start += MARK.len(),
            b'-' | b'<' if start == 0 => match prose_end(src, start) {
                Some(end) => start = end,
                None => break,
            },
            _ => break,
        }
    }
    start
}

/// True when the next code after a newline is the `else` of the `if` above it.
pub fn else_follows(src: &[u8], start: usize) -> bool {
    let next = next_code(src, start);
    src[next..].starts_with(b"else") && !is_word(at(src, next + 4))
}

/// `%in%`, `%>%`: closed on its own line, or a lone `%`.
fn percent_end(src: &[u8], start: usize) -> usize {
    let end = line_end(src, start);
    let mut i = start + 1;
    while i < end {
        if src[i] == b'%' {
            return i + 1;
        }
        i += 1;
    }
    start + 1
}

/// One past the quote that closes the one at `open`. The text may span lines.
fn quote_end(src: &[u8], open: usize) -> Option<usize> {
    let delim = src[open];
    let mut next = open + 1;
    while next < src.len() {
        let byte = src[next];
        if byte == b'\\' {
            next += 2;
        } else if byte == delim {
            return Some(next + 1);
        } else {
            next += 1;
        }
    }
    None
}

/// The bracket that opens the text of `r"--(...)--"`.
fn raw_open(src: &[u8], start: usize) -> Option<usize> {
    if !matches!(at(src, start + 1), b'"' | b'\'') {
        return None;
    }
    let mut open = start + 2;
    while open < src.len() && src[open] == b'-' {
        open += 1;
    }
    matches!(at(src, open), b'(' | b'[' | b'{').then_some(open)
}

/// `r"(...)"`, `R'--[...]--'`: nothing is escaped, and the closing bracket
/// carries the dashes of the opening one.
fn raw_end(src: &[u8], start: usize) -> Option<usize> {
    let open = raw_open(src, start)?;
    let dashes = open - start - 2;
    let quote = at(src, start + 1);
    let close = match at(src, open) {
        b'(' => b')',
        b'[' => b']',
        _ => b'}',
    };
    let tail_len = 2 + dashes;
    if src.len() < open + tail_len {
        return None;
    }
    let limit = src.len() - tail_len;
    let mut i = open + 1;
    while i <= limit {
        if src[i] == close && src[i + 1 + dashes] == quote {
            let mut ok = true;
            let mut d = 0;
            while d < dashes {
                if src[i + 1 + d] != b'-' {
                    ok = false;
                    break;
                }
                d += 1;
            }
            if ok {
                return Some(i + tail_len);
            }
        }
        i += 1;
    }
    None
}

/// `1`, `1.`, `.5e-3`, `0x1Fp2`, and the `L` or `i` that types it.
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X');
    let mut end = if hexadecimal {
        let mut i = start + 2;
        while i < src.len() && (src[i].is_ascii_hexdigit() || src[i] == b'.') {
            i += 1;
        }
        i
    } else {
        let mut i = start;
        while i < src.len() && (src[i].is_ascii_digit() || src[i] == b'.') {
            i += 1;
        }
        i
    };
    let exponent = if hexadecimal { b'p' } else { b'e' };
    if at(src, end).to_ascii_lowercase() == exponent {
        let digits = end + 1 + usize::from(matches!(at(src, end + 1), b'+' | b'-'));
        if at(src, digits).is_ascii_digit() {
            end = digits;
            while end < src.len() && src[end].is_ascii_digit() {
                end += 1;
            }
        }
    }
    end + usize::from(matches!(at(src, end), b'L' | b'i'))
}

/// The prose of an R Markdown notebook that starts at `start`: from the front
/// matter or the text at the top to the first ```` ```{r} ```` line, and from
/// the fence that closes a chunk to the next one. `None` where code stands.
#[inline]
fn prose_end(src: &[u8], start: usize) -> Option<usize> {
    let first = at(src, start);
    if start > 0 && first != b'`' {
        return None;
    }
    let fence = first == b'`' && src[start..].starts_with(b"```") && (start == 0 || src[start - 1] == b'\n');
    let top = start == 0 && (src.starts_with(b"---") || first == b'<');
    if !top && !fence {
        return None;
    }
    let opens = |line: usize| src[line..].starts_with(b"```{r") || src[line..].starts_with(b"```{R");
    let mut line = if top || opens(start) { start } else { line_end(src, start) + 1 };
    while line < src.len() {
        if opens(line) {
            return Some(line_end(src, line));
        }
        line = line_end(src, line) + 1;
    }
    fence.then_some(src.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(src: &str) -> Vec<(Class, &str)> {
        let mut tokens = Vec::new();
        let mut start = 0;
        while start < src.len() {
            let (class, end) = scan(src.as_bytes(), start);
            assert!(end > start, "no progress at {start} in {src:?}");
            if class != Class::Blank {
                tokens.push((class, &src[start..end]));
            }
            start = end;
        }
        tokens
    }

    #[test]
    fn dots_belong_to_names_and_numbers() {
        use Class::*;
        assert_eq!(cut("is.na .x ... .5 1. 1e-5L 0x1FL 2i"), [
            (Word, "is.na"), (Word, ".x"), (Word, "..."), (Number, ".5"), (Number, "1."), (Number, "1e-5L"), (Number, "0x1FL"),
            (Number, "2i"),
        ]);
    }

    #[test]
    fn operators_are_read_whole() {
        let texts: Vec<&str> = cut("a<<-b->>c|>d:::e[[f %in% g:=h").into_iter().map(|token| token.1).collect();
        assert_eq!(texts, ["a", "<<-", "b", "->>", "c", "|>", "d", ":::", "e", "[[", "f", "%in%", "g", ":=", "h"]);
    }

    #[test]
    fn strings_span_lines_and_raw_ones_escape_nothing() {
        use Class::*;
        assert_eq!(cut("'a\\'\nb' r\"-(\\)\" )-\" `a b` r"), [
            (Text, "'a\\'\nb'"), (Text, "r\"-(\\)\" )-\""), (Quoted, "`a b`"), (Word, "r"),
        ]);
        assert_eq!(cut("r'(a\nb"), [(Broken, "r'(a\nb")]);
        assert_eq!(cut("'a\nb"), [(Broken, "'a"), (Newline, "\n"), (Word, "b")]);
    }

    #[test]
    fn a_notebook_is_code_only_inside_its_chunks() {
        let code: Vec<&str> = cut("---\ntitle: It's\n---\n```{r, echo=FALSE}\nx\n```\nisn't\n```{r}\ny\n```\nend's\n")
            .into_iter()
            .filter(|token| !matches!(token.0, Class::Comment | Class::Newline))
            .map(|token| token.1)
            .collect();
        assert_eq!(code, ["x", "y"]);
    }

    #[test]
    fn an_else_is_found_past_comments() {
        assert!(else_follows(b"  # note\n\n else b", 0));
        assert!(!else_follows(b"\nelsewhere", 0));
    }
}
