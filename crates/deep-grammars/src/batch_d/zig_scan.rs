//! Where the words, numbers, operators, strings and comments of Zig end.
//! Stateless, and one for both readers.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    Comment,
    /// Also `@"any text"`.
    Word,
    Number,
    /// A string, a character, or lines that each begin with `\\`.
    Text,
    /// Text that never closes.
    Broken,
    Sign,
    Other,
}

/// The operators and marks of more than one byte, the longest first.
const SIGNS: &[&[u8]] = &[
    b"<<|=", b"...", b"+%=", b"+|=", b"-%=", b"-|=", b"*%=", b"*|=", b"<<=", b">>=", b"<<|", b"..", b".*", b".?", b"==", b"=>", b"!=",
    b"<=", b">=", b"<<", b">>", b"+%", b"+|", b"++", b"+=", b"-%", b"-|", b"->", b"-=", b"*%", b"*|", b"**", b"*=", b"/=", b"%=", b"&=",
    b"||", b"|=", b"^=",
];

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | 0x0c)
}

pub fn in_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn line(src: &[u8], start: usize) -> usize {
    past(src, start, |byte| byte != b'\n' && byte != b'\r')
}

/// The end of the literal whose quote is at `start`. It ends in its line.
fn quoted(src: &[u8], start: usize) -> (Sort, usize) {
    let quote = at(src, start);
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' if !matches!(at(src, end + 1), b'\n' | b'\r') => end += 2,
            b'\n' | b'\r' => break,
            byte if byte == quote => return (Sort::Text, end + 1),
            _ => end += 1,
        }
    }
    (Sort::Broken, end.min(src.len()))
}

/// Lines of `\\` text that follow each other (including across `//` comments)
/// are one text.
fn lines(src: &[u8], start: usize) -> usize {
    let mut end = line(src, start);
    let mut at = end;
    loop {
        let next = past(src, at, is_blank);
        if src[next..].starts_with(b"\\\\") {
            end = line(src, next);
            at = end;
        } else if src[next..].starts_with(b"//") {
            at = line(src, next);
        } else {
            return end;
        }
    }
}

/// `1_000`, `0xff`, `0x1.8p3`, `1.5e-3`. The `..` of `0..n` is no part of it.
fn number(src: &[u8], start: usize) -> usize {
    let hex = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X');
    let digits = |from: usize| {
        let end = past(src, from, in_word);
        let signed = matches!(at(src, end), b'+' | b'-') && at(src, end + 1).is_ascii_digit();
        match at(src, end - 1) {
            b'e' | b'E' if signed && !hex => past(src, end + 1, in_word),
            b'p' | b'P' if signed && hex => past(src, end + 1, in_word),
            _ => end,
        }
    };
    let whole = digits(start);
    let part = at(src, whole + 1);
    let fraction = at(src, whole) == b'.' && (part.is_ascii_digit() || hex && part.is_ascii_hexdigit());
    if fraction { digits(whole + 1) } else { whole }
}

/// What stands at `start`, and where it ends.
pub fn next(src: &[u8], start: usize) -> (Sort, usize) {
    let byte = at(src, start);
    let sign = |sign: &&&[u8]| src[start..].starts_with(sign);
    match byte {
        _ if is_blank(byte) => (Sort::Blank, past(src, start, is_blank)),
        b'/' if at(src, start + 1) == b'/' => (Sort::Comment, line(src, start)),
        b'\\' if at(src, start + 1) == b'\\' => (Sort::Text, lines(src, start)),
        b'"' | b'\'' => quoted(src, start),
        b'@' if at(src, start + 1) == b'"' => match quoted(src, start + 1) {
            (Sort::Text, end) => (Sort::Word, end),
            broken => broken,
        },
        b'0'..=b'9' => (Sort::Number, number(src, start)),
        _ if in_word(byte) => (Sort::Word, past(src, start, in_word)),
        b'(' | b')' | b'[' | b']' | b'{' | b'}' | b',' | b';' | b':' | b'@' | b'~' | b'?' => (Sort::Sign, start + 1),
        b'.' | b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^' => {
            (Sort::Sign, start + SIGNS.iter().find(sign).map_or(1, |sign| sign.len()))
        }
        _ => (Sort::Other, start + 1),
    }
}

/// True where `word` is the operator of `async f()` or `await frame`, the way
/// Zig wrote them once, and `after` starts behind it. Now both are names.
pub fn waits(word: &[u8], after: &[u8]) -> bool {
    let start = past(after, 0, is_blank);
    let end = past(after, start, in_word);
    matches!(word, b"async" | b"await") && start > 0 && (at(after, start) == b'@' || end > start && !is_keyword(&after[start..end]))
}

/// True for a word that names nothing by itself: `if`, `struct`, `try`.
pub fn is_keyword(word: &[u8]) -> bool {
    const KEYWORDS: &[&[u8]] = &[
        b"addrspace", b"align", b"allowzero", b"and", b"anyframe", b"anytype", b"asm", b"bitpack", b"break", b"callconv", b"catch",
        b"comptime", b"const", b"continue", b"defer", b"else", b"enum", b"errdefer", b"error", b"export", b"extern", b"false", b"fn", b"for",
        b"if", b"inline", b"linksection", b"noalias", b"noinline", b"nosuspend", b"null", b"opaque", b"or", b"orelse", b"packed", b"pub",
        b"resume", b"return", b"struct", b"suspend", b"switch", b"test", b"threadlocal", b"true", b"try", b"undefined", b"union",
        b"unreachable", b"usingnamespace", b"var", b"volatile", b"while",
    ];
    KEYWORDS.binary_search(&word).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(src: &str) -> Vec<(Sort, &str)> {
        let (mut start, mut out) = (0, Vec::new());
        while start < src.len() {
            let (sort, end) = next(src.as_bytes(), start);
            assert!(end > start, "{src} stops at {start}");
            if sort != Sort::Blank {
                out.push((sort, &src[start..end]));
            }
            start = end;
        }
        out
    }

    #[test]
    fn a_number_ends_before_a_range_and_a_member() {
        for (src, number) in [("0..n", "0"), ("1.5e-3+x", "1.5e-3"), ("0x1.8p-3;", "0x1.8p-3"), ("0xe-1", "0xe"), ("1_000.max", "1_000")] {
            assert_eq!(words(src)[0], (Sort::Number, number), "{src}");
        }
    }

    #[test]
    fn a_literal_ends_with_its_quote_or_its_line() {
        assert_eq!(words(r#""a\"b" 'c'"#), [(Sort::Text, r#""a\"b""#), (Sort::Text, "'c'")]);
        assert_eq!(words("\"a\nb"), [(Sort::Broken, "\"a"), (Sort::Word, "b")]);
        assert_eq!(words("@\"a b\".c")[0], (Sort::Word, "@\"a b\""));
        assert_eq!(words("\\\\a \"\n  \\\\b\n;"), [(Sort::Text, "\\\\a \"\n  \\\\b"), (Sort::Sign, ";")]);
        assert_eq!(
            words("\\\\a\n  // mid\n  \\\\b\n  // after\n;"),
            [(Sort::Text, "\\\\a\n  // mid\n  \\\\b"), (Sort::Comment, "// after"), (Sort::Sign, ";")]
        );
    }

    #[test]
    fn the_longest_sign_is_taken() {
        assert_eq!(words("a.*.?+%=b"), [(Sort::Word, "a"), (Sort::Sign, ".*"), (Sort::Sign, ".?"), (Sort::Sign, "+%="), (Sort::Word, "b")]);
        assert_eq!(words("//a\n<<|=")[1], (Sort::Sign, "<<|="));
    }

    #[test]
    fn async_waits_for_what_is_called() {
        assert!(waits(b"async", b" run()") && waits(b"await", b" @frame()"));
        assert!(!waits(b"async", b"(run)") && !waits(b"await", b" = 1") && !waits(b"async", b" and x") && !waits(b"run", b" x"));
    }
}
