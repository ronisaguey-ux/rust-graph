//! Where the words, numbers, operators, strings and comments of Solidity end,
//! and which brackets belong together. Stateless, also for the Yul in an
//! `assembly` block.

/// What an operator between two values does, from the loosest to the tightest:
/// the precedence of the Solidity documentation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Either,
    Both,
    /// `==`, `!=`
    Equals,
    Compare,
    Or,
    Xor,
    And,
    Shift,
    Plus,
    Times,
    /// `**`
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
    pub start: usize,
    pub end: usize,
}

const OPERATORS: &[&[u8]] = &[
    b">>>=", b">>>", b"<<=", b">>=", b"**", b"=>", b":=", b"->", b"==", b"!=", b"<=", b">=", b"&&", b"||", b"++", b"--", b"+=", b"-=",
    b"*=", b"/=", b"%=", b"&=", b"|=", b"^=", b"<<", b">>",
];

/// The level of an operator that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"==" | b"!=" => Level::Equals,
        b"<" | b">" | b"<=" | b">=" => Level::Compare,
        b"|" => Level::Or,
        b"^" => Level::Xor,
        b"&" => Level::And,
        b"<<" | b">>" | b">>>" => Level::Shift,
        b"+" | b"-" => Level::Plus,
        b"*" | b"/" | b"%" => Level::Times,
        b"**" => Level::Power,
        _ => return None,
    })
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of the string whose quote is at `start`. It ends in its line, unless
/// a `\` stands before the line does.
fn quoted(src: &[u8], start: usize) -> Option<usize> {
    let quote = at(src, start);
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' => end += 2,
            b'\n' => return None,
            byte if byte == quote => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// `1_000.5e-3`, `.5`, `0xff`. The dot of `1.max` belongs to no number.
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X');
    let mut dotted = at(src, start) == b'.';
    let mut end = start + usize::from(dotted);
    loop {
        end = past(src, end, in_word);
        match at(src, end) {
            b'-' if !hexadecimal && matches!(src[end - 1], b'e' | b'E') => end += 1,
            b'.' if !dotted && !hexadecimal && at(src, end + 1).is_ascii_digit() => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// The token at `start`.
pub fn next(src: &[u8], start: usize) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    let line = || past(src, start, |byte| byte != b'\n');
    let text = |quote: usize| match quoted(src, quote) {
        Some(end) => cut(Sort::Text, end),
        None => cut(Sort::Broken, line()),
    };
    if start == 0 && src.starts_with(b"\xef\xbb\xbf") {
        return cut(Sort::Blank, 3);
    }
    match (src[start], at(src, start + 1)) {
        (byte, _) if byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00) => {
            cut(Sort::Blank, past(src, start, |byte| byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00)))
        }
        (b'/', b'/') => cut(Sort::Comment, line()),
        (b'/', b'*') => {
            let close = src[start..].windows(2).skip(2).position(|pair| pair == b"*/");
            cut(Sort::Comment, close.map_or(src.len(), |found| start + found + 4))
        }
        (b'"' | b'\'', _) => text(start),
        (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => {
            cut(Sort::Number, number_end(src, start))
        }
        (byte, _) if starts_word(byte) => {
            let end = past(src, start, in_word);
            // `hex"00ff"`, `unicode"..."`
            let marks = matches!(&src[start..end], b"hex" | b"unicode") && matches!(at(src, end), b'"' | b'\'');
            if marks { text(end) } else { cut(Sort::Word, end) }
        }
        (byte, _) if byte.is_ascii_punctuation() && !matches!(byte, b'\\' | b'#' | b'@' | b'`') => {
            let known = OPERATORS.iter().find(|op| src[start..].starts_with(op));
            cut(Sort::Operator, start + known.map_or(1, |op| op.len()))
        }
        _ => cut(Sort::Other, start + 1),
    }
}

/// The index of the closer of each opener and the other way round. A bracket
/// that has none is its own.
pub fn pairs(src: &[u8], code: &[Raw]) -> Vec<usize> {
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let (mut open, mut braces): (Vec<usize>, usize) = (Vec::new(), 0);
    for (index, token) in code.iter().enumerate().filter(|(_, token)| token.sort == Sort::Operator) {
        let opener = match src[token.start] {
            b'(' | b'[' | b'{' => {
                braces += usize::from(src[token.start] == b'{');
                open.push(index);
                continue;
            }
            b')' => b'(',
            b']' => b'[',
            b'}' => b'{',
            _ => continue,
        };
        // A brace closes what was left open in it; another closer only its own.
        let found = match open.last() {
            Some(last) if src[code[*last].start] == opener => Some(open.len() - 1),
            _ if opener == b'{' && braces > 0 => open.iter().rposition(|index| src[code[*index].start] == opener),
            _ => None,
        };
        if let Some(found) = found {
            (mates[index], mates[open[found]]) = (open[found], index);
            open.truncate(found);
            braces -= usize::from(opener == b'{');
        }
    }
    mates
}

#[cfg(test)]
mod tests {
    use super::{next, Sort};

    /// The tokens of `src` that are not blank, with a `!` after broken ones.
    fn cut(src: &str) -> String {
        let (mut found, mut start) = (Vec::new(), 0);
        while start < src.len() {
            let token = next(src.as_bytes(), start);
            start = token.end;
            if token.sort != Sort::Blank {
                let mark = if matches!(token.sort, Sort::Broken | Sort::Other) { "!" } else { "" };
                found.push(format!("{}{mark}", &src[token.start..token.end]));
            }
        }
        found.join(" ~ ")
    }

    #[test]
    fn numbers_keep_their_dots_and_exponents() {
        assert_eq!(cut("1_000.5e-3 .5 0xfe-1 1.max 2e10"), "1_000.5e-3 ~ .5 ~ 0xfe ~ - ~ 1 ~ 1 ~ . ~ max ~ 2e10");
    }

    #[test]
    fn a_string_ends_in_its_line() {
        assert_eq!(cut("hex'00' unicode\"é\" hex \"a\\\"b\"\n\"c\n d"), "hex'00' ~ unicode\"é\" ~ hex ~ \"a\\\"b\" ~ \"c! ~ d");
    }

    #[test]
    fn the_longest_operator_wins() {
        assert_eq!(cut("a>>>=b**c x:=y /**/ a/* */b"), "a ~ >>>= ~ b ~ ** ~ c ~ x ~ := ~ y ~ /**/ ~ a ~ /* */ ~ b");
    }

    #[test]
    fn what_never_closes_runs_to_the_end() {
        assert_eq!(cut("a /* b\nc"), "a ~ /* b\nc");
        assert_eq!(cut("/*/ a"), "/*/ a");
        assert_eq!(cut("a # b"), "a ~ #! ~ b");
    }
}
