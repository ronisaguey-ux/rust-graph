//! Where the pieces of a Visual Basic file end: words, numbers, strings, XML
//! and what stands between statements. Std only.
//!
//! Every function takes the whole source and a byte offset.

pub fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

/// How many bytes the blank at `start` has, 0 when there is none. A byte order
/// mark and a space that does not break are blanks.
fn blank(src: &[u8], start: usize) -> usize {
    match at(src, start) {
        b' ' | b'\t' | 0x0b | 0x0c => 1,
        0xc2 if at(src, start + 1) == 0xa0 => 2,
        0xef if at(src, start + 1) == 0xbb && at(src, start + 2) == 0xbf => 3,
        _ => 0,
    }
}

pub fn blanks_end(src: &[u8], mut start: usize) -> usize {
    loop {
        match blank(src, start) {
            0 => return start,
            width => start += width,
        }
    }
}

pub fn is_break(byte: u8) -> bool {
    matches!(byte, b'\n' | b'\r')
}

/// Where the line that `start` is on ends, its break left out.
pub fn line_end(src: &[u8], start: usize) -> usize {
    let start = start.min(src.len());
    src[start..].iter().position(|byte| is_break(*byte)).map_or(src.len(), |width| start + width)
}

/// Behind the line break at `start`.
pub fn break_end(src: &[u8], start: usize) -> usize {
    start + if at(src, start) == b'\r' && at(src, start + 1) == b'\n' { 2 } else { 1 }
}

pub fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

pub fn starts_word(src: &[u8], start: usize) -> bool {
    let byte = at(src, start);
    is_word(byte) && !byte.is_ascii_digit() && blank(src, start) == 0 || byte == b'[' && is_word(at(src, start + 1))
}

/// Behind the word at `start`: `name`, `name$`, `[If]`.
pub fn word_end(src: &[u8], start: usize) -> usize {
    let bracket = at(src, start) == b'[';
    let mut end = start + usize::from(bracket);
    while is_word(at(src, end)) && blank(src, end) == 0 {
        end += 1;
    }
    let next = at(src, end + 1);
    match at(src, end) {
        b']' if bracket => end + 1,
        // A type character. `a!b` looks `b` up and `a &b` joins.
        b'$' | b'%' | b'@' => end + 1,
        b'&' | b'!' | b'#' if matches!(next, b',' | b')' | b'\r' | b'\n' | 0) => end + 1,
        _ => end,
    }
}

/// The longest word that means something is shorter.
pub const LONGEST: usize = 16;

/// The word at `start` in lower case, and its length: 0 for one that is too
/// long or in brackets.
pub fn lower(src: &[u8], start: usize) -> ([u8; LONGEST], usize) {
    let mut text = [0; LONGEST];
    let end = if starts_word(src, start) && at(src, start) != b'[' { word_end(src, start) } else { start };
    let length = end - start;
    if length > LONGEST {
        return (text, 0);
    }
    for (to, from) in text.iter_mut().zip(&src[start..end]) {
        *to = from.to_ascii_lowercase();
    }
    (text, length)
}

/// True when the word at `start` is `word`, which is in lower case.
#[inline]
pub fn is(src: &[u8], start: usize, word: &[u8]) -> bool {
    if word.is_empty() {
        return false;
    }
    let end = start + word.len();
    let Some(slice) = src.get(start..end) else {
        return false;
    };
    if !slice.eq_ignore_ascii_case(word) {
        return false;
    }
    let after = at(src, end);
    if is_word(after) && blank(src, end) == 0 {
        return false;
    }
    !matches!(after, b'$' | b'%' | b'@')
        && !(matches!(after, b'&' | b'!' | b'#') && matches!(at(src, end + 1), b',' | b')' | b'\r' | b'\n' | 0))
}

/// Behind the number at `start`: `1`, `.5`, `1.5E+3`, `&HFF`, `10UL`, `1@`.
pub fn number_end(src: &[u8], start: usize) -> usize {
    let digits = |mut end: usize| {
        while at(src, end).is_ascii_digit() || at(src, end) == b'_' && at(src, end + 1).is_ascii_digit() {
            end += 1;
        }
        end
    };
    let mut end = start;
    if at(src, start) == b'&' {
        end += 2;
        while at(src, end).is_ascii_hexdigit() || at(src, end) == b'_' {
            end += 1;
        }
    } else {
        end = digits(end);
        if at(src, end) == b'.' && at(src, end + 1).is_ascii_digit() {
            end = digits(end + 1);
        }
        if matches!(at(src, end), b'e' | b'E') {
            let sign = usize::from(matches!(at(src, end + 1), b'+' | b'-'));
            if at(src, end + 1 + sign).is_ascii_digit() {
                end = digits(end + 1 + sign);
            }
        }
    }
    let suffix = src[end.min(src.len())..].iter().take_while(|byte| is_word(**byte)).count();
    let text = &src[end.min(src.len())..][..suffix];
    if suffix > 0 && suffix < 3 && text.iter().all(|byte| b"usildfrUSILDFR".contains(byte)) {
        return end + suffix;
    }
    match at(src, end) {
        b'%' | b'@' | b'#' | b'!' if suffix == 0 => end + 1,
        b'&' if !is_word(at(src, end + 1)) && at(src, end + 1) != b'"' => end + 1,
        _ => end,
    }
}

/// Behind the `/' ... '/` block comment that opens at `start`. Block comments
/// may nest.
pub fn block_comment_end(src: &[u8], start: usize) -> usize {
    let mut depth = 1u32;
    let mut end = start + 2;
    while end < src.len() {
        match (at(src, end), at(src, end + 1)) {
            (b'/', b'\'') => {
                depth += 1;
                end += 2;
            }
            (b'\'', b'/') => {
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

/// Behind the `!"..."` escaped string that opens at `start`. `\"` and `""`
/// both escape a quote inside it.
pub fn escaped_string_end(src: &[u8], start: usize) -> Result<usize, usize> {
    let mut end = start + 2;
    while end < src.len() {
        match src[end] {
            b'\\' if end + 1 < src.len() => end += 2,
            b'"' if at(src, end + 1) == b'"' => end += 2,
            b'"' => return Ok(end + 1),
            _ => end += 1,
        }
    }
    Err(line_end(src, start))
}

/// Behind a `#` directive at `start`, including any lines joined by trailing
/// `_` line continuations.
pub fn directive_end(src: &[u8], start: usize) -> usize {
    let mut end = line_end(src, start);
    loop {
        let mut back = end;
        while back > start && matches!(at(src, back - 1), b' ' | b'\t') {
            back -= 1;
        }
        if back > start && at(src, back - 1) == b'_' && (back == start + 1 || !is_word(at(src, back - 2))) && end < src.len() {
            end = line_end(src, break_end(src, end));
        } else {
            return end;
        }
    }
}

/// Behind the string that opens at `start`, which may span lines; the end of
/// the line as the error when it never closes. `"a"c` is a character.
pub fn string_end(src: &[u8], start: usize) -> Result<usize, usize> {
    let mut end = start + 1;
    while end < src.len() {
        if src[end] == b'"' {
            if at(src, end + 1) != b'"' {
                let character = matches!(at(src, end + 1), b'c' | b'C') && !is_word(at(src, end + 2));
                return Ok(end + 1 + usize::from(character));
            }
            end += 1;
        }
        end += 1;
    }
    Err(line_end(src, start))
}

/// Behind the `$"..."` at `start`, and what its holes hold: `{value,8:format}`.
/// The holes may hold strings, also interpolated ones.
pub fn interpolated(src: &[u8], start: usize) -> (Result<usize, usize>, Vec<(usize, usize)>) {
    let mut holes = Vec::new();
    // Where each open hole starts, and how many brackets are open in it.
    let mut open: Vec<(usize, u32)> = Vec::new();
    let mut end = start + 2;
    while end < src.len() {
        let (byte, next) = (src[end], at(src, end + 1));
        match (open.last_mut(), byte) {
            (None, b'{' | b'}') if next == byte => end += 1,
            (None, b'"') if next == b'"' => end += 1,
            (None, b'"') => return (Ok(end + 1), holes),
            (None, b'{') => open.push((end + 1, 0)),
            (Some((_, depth)), b'(' | b'{') => *depth += 1,
            (Some((_, depth)), b')') => *depth = depth.saturating_sub(1),
            (Some((_, depth)), b'}') if *depth > 0 => *depth -= 1,
            (Some((from, 0)), b',' | b':' | b'}') => {
                if *from <= end {
                    holes.push((*from, end));
                }
                // What is left is the width and the format.
                let rest = src[end..].iter().position(|byte| matches!(byte, b'}' | b'"')).unwrap_or(src.len() - end);
                end += rest;
                if at(src, end) == b'"' {
                    return (Ok(end + 1), holes);
                }
                open.pop();
            }
            (Some(_), b'"') => match string_end(src, end) {
                Ok(close) => end = close - 1,
                Err(line) => return (Err(line), holes),
            },
            _ => {}
        }
        end += 1;
    }
    (Err(line_end(src, start)), holes)
}

/// Behind the `%>` that closes the `<%` at `start`, counting nested `<% ... %>`.
fn embedded_end(src: &[u8], start: usize) -> Option<usize> {
    let mut depth = 1u32;
    let mut end = start + 2;
    while end + 1 < src.len() {
        match (src[end], src[end + 1]) {
            (b'<', b'%') => {
                depth += 1;
                end += 2;
            }
            (b'%', b'>') => {
                depth -= 1;
                end += 2;
                if depth == 0 {
                    return Some(end);
                }
            }
            (b'"', _) => end = string_end(src, end).ok()?,
            (b'\'', _) => end = line_end(src, end),
            _ => end += 1,
        }
    }
    None
}

/// Behind `mark` starting at or after `from`.
#[inline]
fn find_mark(src: &[u8], mut from: usize, mark: &[u8]) -> Option<usize> {
    let first = *mark.first()?;
    while let Some(offset) = src.get(from..)?.iter().position(|&b| b == first) {
        let pos = from + offset;
        if src.get(pos..pos + mark.len()) == Some(mark) {
            return Some(pos + mark.len());
        }
        from = pos + 1;
    }
    None
}

/// Behind the XML literal at `start`, or `None` when it is none or never
/// closes: `<a b="c"><d/></a>`, `<!-- a -->`, `<![CDATA[...]]>`.
pub fn xml_end(src: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0u32;
    let mut end = start;
    // `<?xml ...?>` starts an XML document prolog that continues through
    // comments and processing instructions until its root element or `<%= ... %>`.
    let mut prolog = src[start..].get(..5).is_some_and(|head| head.eq_ignore_ascii_case(b"<?xml"))
        && !is_word(at(src, start + 5))
        && at(src, start + 5) != b'-';
    loop {
        let next = at(src, end + 1);
        end = match next {
            _ if src[end..].starts_with(b"<!--") => find_mark(src, end + 4, b"-->")?,
            _ if src[end..].starts_with(b"<![CDATA[") => find_mark(src, end + 9, b"]]>")?,
            b'?' => find_mark(src, end + 2, b"?>")?,
            b'%' => embedded_end(src, end)?,
            b'!' => src.get(end + 2..)?.iter().position(|&b| b == b'>').map(|o| end + 2 + o + 1)?,
            b'/' => {
                depth = depth.checked_sub(1)?;
                src.get(end + 2..)?.iter().position(|&b| b == b'>').map(|o| end + 2 + o + 1)?
            }
            b'<' if at(src, end + 2) == b'%' => {
                let close = tag_end(src, end)?;
                depth += u32::from(src[close - 2] != b'/');
                prolog = false;
                close
            }
            _ if next == b'_' || next.is_ascii_alphabetic() => {
                let close = tag_end(src, end)?;
                depth += u32::from(src[close - 2] != b'/');
                prolog = false;
                close
            }
            _ => return None,
        };
        if depth == 0 {
            if prolog {
                let mut peek = end;
                while matches!(at(src, peek), b' ' | b'\t' | b'\r' | b'\n') {
                    peek += 1;
                }
                if at(src, peek) == b'<' {
                    end = peek;
                    continue;
                }
            }
            return Some(end);
        }
        end += src[end..].iter().position(|byte| *byte == b'<')?;
    }
}

/// Behind the `>` of the tag at `start`.
fn tag_end(src: &[u8], start: usize) -> Option<usize> {
    let mut quote = None;
    let mut index = start + 1;
    while index < src.len() {
        let byte = src[index];
        match (quote, byte) {
            (Some(open), b) if open == b => {
                quote = None;
                index += 1;
            }
            (None, b'"' | b'\'') => {
                quote = Some(byte);
                index += 1;
            }
            (None, b'>') => return Some(index + 1),
            (None, b'<') => {
                if at(src, index + 1) == b'%' {
                    index = embedded_end(src, index)?;
                } else {
                    return None;
                }
            }
            _ => index += 1,
        }
    }
    None
}

/// Behind the `_` at `start` that continues the line, its break included.
pub fn continuation(src: &[u8], start: usize) -> Option<usize> {
    if at(src, start) != b'_' || is_word(at(src, start + 1)) {
        return None;
    }
    let mut end = blanks_end(src, start + 1);
    if at(src, end) == b'\'' {
        end = line_end(src, end);
    }
    is_break(at(src, end)).then(|| break_end(src, end))
}

/// The word of the directive at `start`, a line that starts with `#`. A date
/// starts with a digit.
pub fn directive(src: &[u8], start: usize) -> Option<usize> {
    let word = blanks_end(src, start + 1);
    (at(src, start) == b'#' && at(src, word).is_ascii_alphabetic()).then_some(word)
}

/// True for the directive whose word is at `word` when it starts another branch
/// of an `#If`.
pub fn starts_branch(src: &[u8], word: usize) -> bool {
    is(src, word, b"else") || is(src, word, b"elseif")
}

/// True for `#End If`.
pub fn ends_branch(src: &[u8], word: usize) -> bool {
    is(src, word, b"endif") || is(src, word, b"end") && is(src, blanks_end(src, word + 3), b"if")
}

/// The line of the `#End If` that belongs to the branch that starts at `start`.
pub fn branches_end(src: &[u8], start: usize) -> usize {
    let mut depth = 0u32;
    let mut line = line_end(src, start);
    while line < src.len() {
        line = break_end(src, line);
        let first = blanks_end(src, line);
        if let Some(word) = directive(src, first) {
            if is(src, word, b"if") {
                depth += 1;
            } else if ends_branch(src, word) {
                if depth == 0 {
                    return first;
                }
                depth -= 1;
            }
        }
        line = line_end(src, first);
    }
    src.len()
}

/// The next token at or after `start`, past blanks, breaks, comments and
/// directives, and whether another branch of an `#If` starts before it.
pub fn code(src: &[u8], start: usize) -> (usize, bool) {
    let mut end = start;
    let mut branch = false;
    loop {
        end = blanks_end(src, end);
        if is_break(at(src, end)) {
            end += 1;
        } else if at(src, end) == b'/' && at(src, end + 1) == b'\'' {
            end = block_comment_end(src, end);
        } else if at(src, end) == b'\'' || is(src, end, b"rem") {
            end = line_end(src, end);
        } else if let Some(next) = continuation(src, end) {
            end = next;
        } else if let Some(word) = directive(src, end) {
            branch |= starts_branch(src, word);
            end = directive_end(src, end);
        } else {
            return (end, branch);
        }
    }
}

/// True when nothing but a comment follows on the line.
pub fn ends_line(src: &[u8], start: usize) -> bool {
    let end = blanks_end(src, start);
    matches!(at(src, end), b'\n' | b'\r' | b'\'' | 0) || is(src, end, b"rem")
}

/// Behind the bracket that the `(` at `start` opens, as far as a short look
/// ahead goes: an array's bounds are short, and a nesting bomb is not read
/// again from each of its brackets.
pub fn group_end(src: &[u8], start: usize) -> Option<usize> {
    closed(src, start, 512, b')')
}

/// Behind the attribute that the `<` at `start` opens.
pub fn attribute_end(src: &[u8], start: usize) -> Option<usize> {
    closed(src, start, 4096, b'>')
}

/// Behind the `close` that is in no bracket of its own, `reach` bytes ahead at
/// most.
fn closed(src: &[u8], start: usize, reach: usize, close: u8) -> Option<usize> {
    let src = &src[..src.len().min(start + reach)];
    let (mut depth, mut end) = (0u32, start);
    while end < src.len() {
        match src[end] {
            b'(' => depth += 1,
            b')' => depth = depth.checked_sub(1)?,
            _ => {}
        }
        if depth == 0 && src[end] == close {
            return Some(end + 1);
        }
        match src[end] {
            b'"' => end = string_end(src, end).ok()? - 1,
            _ => {}
        }
        end += 1;
    }
    None
}

/// Behind `()`, `(,)`: a bracket at `start` that holds nothing but commas.
pub fn rank_end(src: &[u8], start: usize) -> Option<usize> {
    let mut end = start + 1;
    while at(src, end) == b',' || blank(src, end) > 0 {
        end += 1;
    }
    (at(src, start) == b'(' && at(src, end) == b')').then_some(end + 1)
}
