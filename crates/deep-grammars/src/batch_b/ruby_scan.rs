//! Where the operators, names and strings of Ruby end. Stateless; what Ruby and
//! Crystal write alike is in `crystal_scan`.

use super::crystal_scan::{at, blanks_end, is_blank, line_end, mark_end, part_end, starts_word, Level, Quotes};

#[inline]
pub fn infix(src: &[u8], start: usize) -> Option<(Level, usize)> {
    let b0 = *src.get(start)?;
    let b1 = at(src, start + 1);
    let b2 = at(src, start + 2);
    let (level, len) = match b0 {
        b'=' => match b1 {
            b'=' => (Level::Equal, if b2 == b'=' { 3 } else { 2 }),
            b'~' => (Level::Equal, 2),
            b'>' => (Level::Pair, 2),
            _ => (Level::Assign, 1),
        },
        b'<' => match b1 {
            b'=' => if b2 == b'>' { (Level::Equal, 3) } else { (Level::Compare, 2) },
            b'<' => if b2 == b'=' { (Level::Assign, 3) } else { (Level::Shift, 2) },
            _ => (Level::Compare, 1),
        },
        b'>' => match b1 {
            b'=' => (Level::Compare, 2),
            b'>' => if b2 == b'=' { (Level::Assign, 3) } else { (Level::Shift, 2) },
            _ => (Level::Compare, 1),
        },
        b'!' => match b1 {
            b'=' | b'~' => (Level::Equal, 2),
            _ => return None,
        },
        b'&' => match b1 {
            b'&' => if b2 == b'=' { (Level::Assign, 3) } else { (Level::And, 2) },
            b'=' => (Level::Assign, 2),
            _ => (Level::Both, 1),
        },
        b'|' => match b1 {
            b'|' => if b2 == b'=' { (Level::Assign, 3) } else { (Level::Or, 2) },
            b'=' => (Level::Assign, 2),
            _ => (Level::Either, 1),
        },
        b'*' => match b1 {
            b'*' => if b2 == b'=' { (Level::Assign, 3) } else { (Level::Power, 2) },
            b'=' => (Level::Assign, 2),
            _ => (Level::Times, 1),
        },
        b'+' | b'-' => if b1 == b'=' { (Level::Assign, 2) } else { (Level::Plus, 1) },
        b'/' | b'%' => if b1 == b'=' { (Level::Assign, 2) } else { (Level::Times, 1) },
        b'^' => if b1 == b'=' { (Level::Assign, 2) } else { (Level::Either, 1) },
        _ => return None,
    };
    Some((level, start + len))
}

/// One past the operator a method may be named: `def []=(key, value)`, `:<=>`.
#[inline]
pub fn operator_name(src: &[u8], start: usize) -> Option<usize> {
    let b0 = *src.get(start)?;
    let b1 = at(src, start + 1);
    let b2 = at(src, start + 2);
    let len = match b0 {
        b'[' if b1 == b']' => {
            if b2 == b'=' && !matches!(at(src, start + 3), b'>' | b'=' | b'~') { 3 } else { 2 }
        }
        b'<' => match b1 {
            b'=' => if b2 == b'>' { 3 } else { 2 },
            b'<' => 2,
            _ => 1,
        },
        b'=' => match b1 {
            b'=' => if b2 == b'=' { 3 } else { 2 },
            b'~' => 2,
            _ => return None,
        },
        b'!' => if matches!(b1, b'=' | b'~' | b'@') { 2 } else { 1 },
        b'~' | b'+' | b'-' => if b1 == b'@' { 2 } else { 1 },
        b'*' => if b1 == b'*' { 2 } else { 1 },
        b'>' => if matches!(b1, b'>' | b'=') { 2 } else { 1 },
        b'/' | b'%' | b'&' | b'|' | b'^' | b'`' => 1,
        _ => return None,
    };
    Some(start + len)
}

/// One past the `=` that belongs to the name of a setter, which ends at `end`
/// without it. `def size = 1` is a method named `size`.
pub fn setter_end(src: &[u8], end: usize) -> Option<usize> {
    let next = at(src, end + 1);
    let named = matches!(next, b'(' | b'\n' | 0) || starts_word(src, blanks_end(src, end + 1));
    (at(src, end) == b'=' && named).then_some(end + 1)
}

/// True when the method whose name starts at `start` has one expression for a
/// body and no `end`: `def size = @size`, `def add(a, b) = a + b`.
pub fn is_endless(src: &[u8], start: usize) -> bool {
    let mut end = blanks_end(src, start);
    loop {
        let from = end;
        end = match operator_name(src, from) {
            Some(end) => end,
            None => mark_end(src, part_end(src, from)),
        };
        if at(src, end) != b'.' || end == from {
            break;
        }
        end += 1;
    }
    if setter_end(src, end).is_some() {
        return false;
    }
    let after = if at(src, blanks_end(src, end)) == b'(' { group_end(src, blanks_end(src, end)) } else { end };
    let equals = blanks_end(src, after);
    at(src, equals) == b'=' && (equals > end) && !matches!(at(src, equals + 1), b'=' | b'~' | b'>')
}

/// One past the `)` of the group at `start`.
fn group_end(src: &[u8], start: usize) -> usize {
    let (mut depth, mut quote) = (0u32, 0u8);
    for (end, byte) in src.iter().copied().enumerate().skip(start).take(4096) {
        match byte {
            _ if quote != 0 => quote = if byte == quote { 0 } else { quote },
            b'"' | b'\'' => quote = byte,
            b'(' => depth += 1,
            b')' if depth == 1 => return end + 1,
            b')' => depth -= 1,
            _ => {}
        }
    }
    src.len()
}

/// One past the character at `start`: `?a`, `?\n`, `?\C-a`, `?\u{1F600}`.
pub fn character(src: &[u8], start: usize) -> Option<usize> {
    let from = start + 1;
    let hex = |from: usize, most: usize| src[from.min(src.len())..].iter().take(most).take_while(|byte| byte.is_ascii_hexdigit()).count();
    let end = match (at(src, from), at(src, from + 1)) {
        (0 | b'\n', _) => return None,
        (byte, _) if is_blank(byte) => return None,
        (b'\\', b'u') if at(src, from + 2) == b'{' => {
            from + 3 + src[from + 3..].iter().take(16).position(|byte| *byte == b'}')? + 1
        }
        (b'\\', b'u') => from + 2 + hex(from + 2, 4),
        (b'\\', b'x') => from + 2 + hex(from + 2, 2),
        (b'\\', b'C' | b'M') if at(src, from + 2) == b'-' => (from + 4).min(src.len()),
        (b'\\', _) => (from + 2).min(src.len()),
        (byte, _) if byte >= 0x80 => from + 1 + src[from + 1..].iter().take_while(|byte| **byte & 0xc0 == 0x80).count(),
        _ => from + 1,
    };
    (!starts_word(src, end) && !at(src, end).is_ascii_digit()).then_some(end)
}

/// What a string that opens with `%` is, and one past what opens it:
/// `%(`, `%w[`, `%r{`, `%q!`.
pub fn percent(src: &[u8], start: usize) -> Option<(Quotes, usize)> {
    let kind = at(src, start + 1);
    let named = matches!(kind, b'q' | b'Q' | b'w' | b'W' | b'i' | b'I' | b'r' | b'x' | b's');
    let end = start + if named { 2 } else { 1 };
    let open = at(src, end);
    let close = match open {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        _ if open.is_ascii_punctuation() => open,
        _ => return None,
    };
    let code = !matches!(kind, b'q' | b'w' | b'i' | b's');
    Some((Quotes { open, close, code, escapes: true, heredoc: None, depth: 0 }, end + 1))
}

/// The heredoc that begins at `start`, and one past what names it: `<<~TEXT`,
/// `<<-'TEXT'`, `<<TEXT`. Unless `heredoc_closes`, it is a shift.
pub fn heredoc(src: &[u8], start: usize) -> Option<(Quotes, usize)> {
    if !src[start..].starts_with(b"<<") {
        return None;
    }
    let indented = matches!(at(src, start + 2), b'~' | b'-');
    let from = start + 2 + usize::from(indented);
    let quote = at(src, from);
    let quoted = matches!(quote, b'"' | b'\'' | b'`');
    let from = from + usize::from(quoted);
    let end = match quoted {
        true => from + src[from..].iter().position(|byte| *byte == quote || *byte == b'\n')?,
        false => part_end(src, from),
    };
    let named = if quoted { at(src, end) == quote } else { starts_word(src, from) };
    if end == from || !named || !(indented || quoted || src[from].is_ascii_uppercase()) {
        return None;
    }
    let raw = quote == b'\'';
    let quotes = Quotes { open: 0, close: 0, code: !raw, escapes: !raw, heredoc: Some(src[from..end].to_vec()), depth: 0 };
    Some((quotes, end + usize::from(quoted)))
}

/// True when a line after the one of `end` is `word` alone.
pub fn heredoc_closes(src: &[u8], end: usize, word: &[u8]) -> bool {
    let mut line = line_end(src, end);
    while line < src.len() {
        let next = line_end(src, line + 1);
        let text = src[line + 1..next].trim_ascii_start();
        if text.strip_suffix(b"\r").unwrap_or(text) == word {
            return true;
        }
        line = next;
    }
    false
}

/// True when the regular expression that `start` opens closes on its line.
pub fn regex_closes(src: &[u8], start: usize) -> bool {
    let mut end = start + 1;
    while end < src.len().min(start + 1024) && src[end] != b'\n' {
        match src[end] {
            b'\\' => end += 1,
            b'/' => return true,
            _ => {}
        }
        end += 1;
    }
    false
}

/// One past the global variable at `start`: `$stdout`, `$1`, `$!`, `$-w`.
pub fn global_end(src: &[u8], start: usize) -> usize {
    match at(src, start + 1) {
        b'-' => part_end(src, start + 2).min(start + 3),
        byte if byte.is_ascii_punctuation() && byte != b'_' => start + 2,
        _ => part_end(src, start + 1),
    }
}

/// One past the comment that `=begin` opens at the start of a line.
pub fn block_comment(src: &[u8], start: usize) -> Option<usize> {
    let line = &src[start..line_end(src, start)];
    if !line.starts_with(b"=begin") || line.get(6).is_some_and(|byte| !byte.is_ascii_whitespace()) {
        return None;
    }
    let close = src[start..].windows(5).position(|text| text == b"\n=end").map(|found| start + found + 1);
    Some(close.map_or(src.len(), |close| line_end(src, close)))
}

pub fn flags_end(src: &[u8], end: usize) -> usize {
    end + src[end..].iter().take_while(|byte| byte.is_ascii_lowercase()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_takes_its_mark_and_its_equals_sign() {
        assert_eq!(setter_end(b"a=(b)", 1), Some(2));
        assert_eq!(setter_end(b"a= b", 1), Some(2));
        assert_eq!(setter_end(b"a == b", 1), None);
        assert_eq!(operator_name(b"[]=(a, b)", 0), Some(3));
        assert_eq!(operator_name(b"[]==a", 0), Some(2));
    }

    #[test]
    fn an_endless_method_has_an_equals_sign_after_its_parameters() {
        for src in [&b"a = 1"[..], b"self.a = 1", b"a(b = ')') = b", b"==(b) = c", b"a? = b"] {
            assert!(is_endless(src, 0), "{}", String::from_utf8_lossy(src));
        }
        for src in [&b"a=(b)"[..], b"a(b = 1)", b"a b = 1", b"==(b)", b"a; b = 1"] {
            assert!(!is_endless(src, 0), "{}", String::from_utf8_lossy(src));
        }
    }

    #[test]
    fn a_question_mark_writes_one_character() {
        let ends = |src: &str| character(src.as_bytes(), 0);
        assert_eq!((ends("?a"), ends("?\\n;"), ends("?\\C-a"), ends("?\\u{41} "), ends("?\u{e9})")), (Some(2), Some(3), Some(5), Some(7), Some(3)));
        assert_eq!((ends("?ab"), ends("? a"), ends("?")), (None, None, None));
    }

    #[test]
    fn a_global_may_be_a_mark() {
        assert_eq!((global_end(b"$'a", 0), global_end(b"$-w", 0), global_end(b"$ab.c", 0)), (2, 3, 3));
    }
}
