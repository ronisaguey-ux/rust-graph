//! Where the words, literals, comments and operators of Elm end, for the
//! cutter in `elm_tokens.rs`. What it shares with Haskell is in
//! `haskell_scan.rs`. Std only.

use super::haskell_scan::{at, block_end, character, line_end, starts_constructor, starts_word, word_end};

/// True if the name of a field or a variable starts at `start`.
pub fn starts_variable(src: &[u8], start: usize) -> bool {
    starts_word(src, start) && !starts_constructor(src, start)
}

/// The end of `.user.name`, if fields stand at `start`.
pub fn fields_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while at(src, end) == b'.' && starts_variable(src, end + 1) {
        end = word_end(src, end + 1);
    }
    end
}

/// The end of a name with the modules before it and the fields after it, and
/// whether it is that of a type, a constructor or a module: `Html.Attributes`,
/// `Dict.empty`, `model.user.name`.
pub fn name_end(src: &[u8], start: usize) -> (usize, bool) {
    let mut end = word_end(src, start);
    if starts_constructor(src, start) {
        while at(src, end) == b'.' && starts_constructor(src, end + 1) {
            end = word_end(src, end + 1);
        }
        let fields = fields_end(src, end);
        return (fields, fields == end);
    }
    end = fields_end(src, end);
    (end, false)
}

pub fn is_symbol(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'#' | b'$' | b'%' | b'&' | b'*' | b'+' | b'-' | b'.' | b'/' | b':' | b'<' | b'=' | b'>' | b'?' | b'@' | b'^' | b'|'
            | b'~'
    )
}

pub fn operator_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while end < src.len() && is_symbol(src[end]) {
        end += 1;
    }
    end
}

/// The end of the text at `start`, and whether it is closed.
pub fn string_end(src: &[u8], start: usize) -> (usize, bool) {
    let long = src[start..].starts_with(b"\"\"\"");
    let mut end = start + if long { 3 } else { 1 };
    while end < src.len() {
        match src[end] {
            b'"' if !long => return (end + 1, true),
            b'"' if src[end..].starts_with(b"\"\"\"") => return (end + 3, true),
            b'\n' if !long => return (end, false),
            b'\\' if at(src, end + 1) != b'\n' => end += 2,
            _ => end += 1,
        }
    }
    (src.len(), false)
}

/// The end of `'a'`, `'\n'` or `'\u{00A0}'`.
pub fn character_end(src: &[u8], start: usize) -> Option<usize> {
    let mut end = character(src, start + 1).1;
    match at(src, start + 1) {
        b'\'' | b'\n' => return None,
        b'\\' => {
            end = character(src, end).1;
            while at(src, end).is_ascii_alphanumeric() || matches!(at(src, end), b'{' | b'}') {
                end += 1;
            }
        }
        _ => {}
    }
    (at(src, end) == b'\'').then_some(end + 1)
}

/// The end of a shader, `[glsl| ... |]`, and whether it is closed.
pub fn shader_end(src: &[u8], start: usize) -> Option<(usize, bool)> {
    let body = src[start..].strip_prefix(b"[glsl|")?;
    let length = body.windows(2).position(|text| text == b"|]");
    Some(length.map_or((src.len(), false), |length| (start + 6 + length + 2, true)))
}

/// The end of what means nothing at `start`, and whether it is a remark.
pub fn trivia_end(src: &[u8], start: usize) -> Option<(usize, bool)> {
    let rest = src.get(start..)?;
    match *rest.first()? {
        b' ' | b'\t' | b'\r' | b'\n' => {
            let mut end = start + 1;
            while end < src.len() && matches!(src[end], b' ' | b'\t' | b'\r' | b'\n') {
                end += 1;
            }
            Some((end, false))
        }
        b'-' if rest.get(1) == Some(&b'-') => Some((line_end(src, start), true)),
        b'{' if rest.get(1) == Some(&b'-') => Some((block_end(src, start), true)),
        0xef if rest.starts_with(b"\xef\xbb\xbf") => Some((start + 3, false)),
        _ => None,
    }
}
