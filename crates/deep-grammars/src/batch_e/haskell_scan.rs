//! Where the words, literals, comments and operators of Haskell end, for the
//! cutter in `haskell_tokens.rs`. Std only.

/// How the text around the code of a literate file is told from the code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    /// A line of code starts with `>`.
    Bird,
    /// Code stands between `\begin{code}` and `\end{code}`.
    Latex,
}

const BEGIN: &[u8] = b"\\begin{code}";
const END: &[u8] = b"\\end{code}";

/// The byte at `at`, or 0 past the end.
#[inline]
pub fn at(src: &[u8], at: usize) -> u8 {
    src.get(at).copied().unwrap_or(0)
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

/// The character at `start`, and where it ends.
pub fn character(src: &[u8], start: usize) -> (char, usize) {
    let first = at(src, start);
    if first < 0x80 {
        return (first as char, start + 1);
    }
    let length = match first {
        0xf0.. => 4,
        0xe0.. => 3,
        _ => 2,
    };
    let end = (start + length).min(src.len());
    let text = std::str::from_utf8(&src[start..end]).ok().and_then(|text| text.chars().next());
    text.map_or((char::REPLACEMENT_CHARACTER, start + 1), |found| (found, end))
}

fn goes_on(found: char) -> bool {
    found.is_alphanumeric() || matches!(found, '_' | '\'')
}

/// A name that starts with a capital letter.
pub fn starts_constructor(src: &[u8], start: usize) -> bool {
    character(src, start).0.is_uppercase()
}

pub fn starts_word(src: &[u8], start: usize) -> bool {
    let found = character(src, start).0;
    found.is_alphabetic() || found == '_'
}

/// The end of a name, with the `#` of a primitive one: `foldl'`, `Int#`.
pub fn word_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < src.len() {
        let (found, next) = character(src, end);
        if !goes_on(found) {
            break;
        }
        end = next;
    }
    hashes_end(src, end)
}

/// The end of the `#` right after a name or a literal, if they belong to it.
fn hashes_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while at(src, end) == b'#' {
        end += 1;
    }
    let alone = !is_symbol(src, end) && !starts_word(src, end) && !at(src, end).is_ascii_digit();
    if alone { end } else { start }
}

/// True for a character that operators are made of.
pub fn is_symbol(src: &[u8], start: usize) -> bool {
    match at(src, start) {
        0..=0x7f => matches!(
            at(src, start),
            b'!' | b'#' | b'$' | b'%' | b'&' | b'*' | b'+' | b'.' | b'/' | b'<' | b'=' | b'>' | b'?' | b'@' | b'\\' | b'^'
                | b'|' | b'-' | b'~' | b':'
        ),
        _ => {
            let found = character(src, start).0;
            !found.is_alphanumeric() && !found.is_whitespace() && found != char::REPLACEMENT_CHARACTER && found != '\u{feff}'
        }
    }
}

pub fn operator_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while is_symbol(src, end) {
        end = character(src, end).1;
    }
    end
}

/// The end of `` `name` ``.
pub fn quoted_end(src: &[u8], start: usize) -> Option<usize> {
    let mut end = start + 1;
    while end < src.len() && (at(src, end) == b' ' || at(src, end) == b'.' || goes_on(character(src, end).0)) {
        end = character(src, end).1;
    }
    (at(src, end) == b'`' && end > start + 1).then_some(end + 1)
}

pub fn number_end(src: &[u8], start: usize) -> usize {
    let run = |mut end: usize, hex: bool| {
        while at(src, end) == b'_' || if hex { at(src, end).is_ascii_hexdigit() } else { at(src, end).is_ascii_digit() } {
            end += 1;
        }
        end
    };
    let hex = at(src, start) == b'0' && matches!(at(src, start + 1) | 0x20, b'x' | b'o' | b'b') && at(src, start + 2).is_ascii_hexdigit();
    let mut end = run(if hex { start + 2 } else { start }, hex);
    if at(src, end) == b'.' && if hex { at(src, end + 1).is_ascii_hexdigit() } else { at(src, end + 1).is_ascii_digit() } {
        end = run(end + 1, hex);
    }
    if at(src, end) | 0x20 == if hex { b'p' } else { b'e' } {
        let digits = end + 1 + usize::from(matches!(at(src, end + 1), b'+' | b'-'));
        if at(src, digits).is_ascii_digit() {
            end = run(digits, false);
        }
    }
    // `1#Word8`
    if at(src, end) == b'#' && starts_constructor(src, end + 1) {
        return word_end(src, end + 1);
    }
    hashes_end(src, end)
}

/// The end of the text at `start`, and whether it is closed.
pub fn string_end(src: &[u8], start: usize) -> (usize, bool) {
    if src[start..].starts_with(b"\"\"\"") {
        if let Some(length) = src[start + 3..].windows(3).position(|text| text == b"\"\"\"") {
            return (start + length + 6, true);
        }
    }
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'"' => return (hashes_end(src, end + 1), true),
            b'\n' => break,
            // `\` and blanks up to the next `\` are not part of the text.
            b'\\' if is_blank(at(src, end + 1)) => {
                let rest = src[end + 1..].iter().position(|byte| !is_blank(*byte)).map_or(src.len(), |gap| end + 1 + gap);
                end = if at(src, rest) == b'\\' { rest + 1 } else { rest };
            }
            b'\\' => end = character(src, end + 1).1.min(src.len()),
            _ => end += 1,
        }
    }
    (end, false)
}

/// The end of `'a'` or `'\n'`; none for the quote before the name of a name.
pub fn character_end(src: &[u8], start: usize) -> Option<usize> {
    let mut end = character(src, start + 1).1;
    if at(src, start + 1) == b'\\' {
        end = character(src, end).1;
        while at(src, end).is_ascii_alphanumeric() || matches!(at(src, end), b'^' | b'[' | b'\\' | b']' | b'_' | b'@') {
            end += 1;
        }
    } else if matches!(at(src, start + 1), b'\'' | b'\n') {
        return None;
    }
    (at(src, end) == b'\'' && end < src.len()).then(|| hashes_end(src, end + 1))
}

pub fn line_end(src: &[u8], start: usize) -> usize {
    src[start..].iter().position(|byte| *byte == b'\n').map_or(src.len(), |length| start + length)
}

/// The end of `{- ... -}`, which may hold others.
pub fn block_end(src: &[u8], start: usize) -> usize {
    let (mut depth, mut end) = (0, start);
    while end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'{', b'-') => {
                depth += 1;
                end += 2;
            }
            (b'-', b'}') => {
                depth -= 1;
                end += 2;
                if depth == 0 {
                    return end;
                }
            }
            _ => end += 1,
        }
    }
    src.len()
}

/// The end of a line of the C preprocessor, with those a `\` adds to it.
fn directive_end(src: &[u8], start: usize) -> Option<usize> {
    let word = start + 1 + src[start + 1..].iter().position(|byte| !matches!(byte, b' ' | b'\t'))?;
    let text = &src[word..word + src[word..].iter().take_while(|byte| byte.is_ascii_alphabetic()).count()];
    let known = matches!(
        text,
        b"if" | b"ifdef" | b"ifndef" | b"else" | b"elif" | b"endif" | b"define" | b"undef" | b"include" | b"error" | b"warning"
            | b"line" | b"pragma"
    );
    if !known && !at(src, word).is_ascii_digit() && !(start == 0 && at(src, 1) == b'!') {
        return None;
    }
    let mut end = line_end(src, start);
    while end < src.len() && (at(src, end - 1) == b'\\' || src[start..end].ends_with(b"\\\r")) {
        end = line_end(src, end + 1);
    }
    Some(end)
}

/// The end of the text between two pieces of code.
fn prose_end(src: &[u8], start: usize) -> usize {
    let mut line = start;
    while line < src.len() {
        let end = line_end(src, line);
        if src[line..].starts_with(BEGIN) {
            return end;
        }
        line = end + 1;
    }
    src.len()
}

/// The end of what means nothing at `start`, and whether it is a remark.
pub fn trivia_end(src: &[u8], start: usize, style: Style) -> Option<(usize, bool)> {
    let fresh = start == 0 || at(src, start - 1) == b'\n';
    match (style, at(src, start)) {
        _ if start >= src.len() => return None,
        (Style::Bird, b'>') if fresh => return Some((start + 1, false)),
        (Style::Bird, byte) if fresh && byte != b'\n' => return Some((line_end(src, start), true)),
        (Style::Latex, _) if start == 0 || fresh && src[start..].starts_with(END) => return Some((prose_end(src, start), true)),
        _ => {}
    }
    match at(src, start) {
        0xef if src[start..].starts_with(b"\xef\xbb\xbf") => Some((start + 3, false)),
        byte if is_blank(byte) => {
            let mut end = start + 1;
            while is_blank(at(src, end)) && (style == Style::Plain || src[end - 1] != b'\n') {
                end += 1;
            }
            Some((end, false))
        }
        b'-' if at(src, start + 1) == b'-' => {
            let end = start + src[start..].iter().take_while(|byte| **byte == b'-').count();
            (!is_symbol(src, end)).then(|| (line_end(src, end), true))
        }
        b'{' if at(src, start + 1) == b'-' => Some((block_end(src, start), true)),
        b'#' if fresh => directive_end(src, start).map(|end| (end, true)),
        0x80.. if character(src, start).0.is_whitespace() => Some((character(src, start).1, false)),
        _ => None,
    }
}

/// How the code of the file is set apart.
pub fn style(src: &[u8]) -> Style {
    let mut start = 0;
    while start < src.len() {
        let line = &src[start..];
        if line.starts_with(BEGIN) {
            return Style::Latex;
        }
        if line.starts_with(b">") {
            return Style::Bird;
        }
        let end = line_end(src, start);
        let text = &src[start..end];
        // No text of a literate file starts like this.
        if text.starts_with(b"{-") || text.starts_with(b"module ") || text.starts_with(b"import ") || text.starts_with(b"-- ") {
            return Style::Plain;
        }
        start = end + 1;
    }
    Style::Plain
}

pub const EXT_SPLICES: u8 = 1 << 0;
pub const EXT_QUOTES: u8 = 1 << 1;
pub const EXT_UNBOXED: u8 = 1 << 2;
pub const EXT_RECURSIVE: u8 = 1 << 3;
pub const EXT_ARROWS: u8 = 1 << 4;
pub const EXT_LABELS: u8 = 1 << 5;

/// Bitmask of the extensions turned on in `LANGUAGE` pragmas in the head of the file, in one pass.
pub fn scan_extensions(src: &[u8]) -> u8 {
    let mut mask = 0u8;
    let mut rest = &src[..src.len().min(1 << 16)];
    while let Some(pos) = rest.iter().position(|&b| b == b'{') {
        rest = &rest[pos..];
        if !rest.starts_with(b"{-#") {
            rest = &rest[1..];
            continue;
        }
        let end = rest[3..].windows(3).position(|text| text == b"#-}").map_or(rest.len(), |i| i + 3);
        let pragma = rest[3..end].trim_ascii_start();
        if pragma.get(..8).is_some_and(|word| word.eq_ignore_ascii_case(b"language")) {
            for word in pragma[8..].split(|&byte| byte == b',').map(<[u8]>::trim_ascii) {
                match word {
                    b"TemplateHaskell" => mask |= EXT_SPLICES | EXT_QUOTES,
                    b"TemplateHaskellQuotes" | b"QuasiQuotes" => mask |= EXT_QUOTES,
                    b"UnboxedTuples" | b"UnboxedSums" => mask |= EXT_UNBOXED,
                    b"RecursiveDo" => mask |= EXT_RECURSIVE,
                    b"Arrows" => mask |= EXT_ARROWS | EXT_RECURSIVE,
                    b"OverloadedLabels" => mask |= EXT_LABELS,
                    _ => {}
                }
            }
        }
        rest = &rest[(end + 3).min(rest.len())..];
    }
    mask
}

/// The column after `text`, which starts at `column`. The first one is 1.
pub fn column_after(column: u32, text: &[u8]) -> u32 {
    text.iter().fold(column, |column, byte| match byte {
        b'\n' => 1,
        b'\t' => (column - 1) / 8 * 8 + 9,
        0x80..=0xbf => column,
        _ => column + 1,
    })
}
