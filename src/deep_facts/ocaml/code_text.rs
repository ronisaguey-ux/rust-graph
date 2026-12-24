//! The code of an OCaml file, without what only looks like code.
//!
//! The line reader takes a word before another word for a call, so prose reads
//! as calls: `(** [iter f a] applies the function f *)` filed `applies`, `the`
//! and `function`. The CST has no comments to subtract, so this reads the
//! bytes by OCaml's own rules: comments nest, and a string or a character
//! inside a comment hides the `*)` it holds.

/// `src` with comments blanked, string contents blanked between their quotes
/// and character literals read as the constant `0`. Every byte keeps its line
/// and column, so a position in the result is a position in the source.
pub(super) fn code_text(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = bytes.to_vec();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"(*") {
            let end = comment_end(bytes, at);
            blank(&mut out[at..end]);
            at = end;
        } else if let Some(end) = string_end(bytes, at) {
            blank(&mut out[at..end]);
            out[at] = b'"';
            out[end - 1] = b'"';
            at = end;
        } else if let Some(end) = character_end(bytes, at) {
            blank(&mut out[at..end]);
            out[at] = b'0';
            at = end;
        } else if is_word(bytes[at]) {
            // A whole name at once: the prime of `x'` opens no character.
            while at < bytes.len() && (is_word(bytes[at]) || bytes[at] == b'\'') {
                at += 1;
            }
        } else {
            at += 1;
        }
    }
    // Only whole characters are blanked, so the bytes are still UTF-8.
    String::from_utf8(out).unwrap_or_default()
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn blank(bytes: &mut [u8]) {
    for byte in bytes {
        if !matches!(byte, b'\n' | b'\r') {
            *byte = b' ';
        }
    }
}

/// The end of the comment that opens at `at`; an unclosed one runs to the end.
fn comment_end(bytes: &[u8], at: usize) -> usize {
    let mut depth = 0usize;
    let mut at = at;
    while at < bytes.len() {
        if bytes[at..].starts_with(b"(*") {
            depth += 1;
            at += 2;
        } else if bytes[at..].starts_with(b"*)") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else {
            at = string_end(bytes, at).or_else(|| character_end(bytes, at)).unwrap_or(at + 1);
        }
    }
    bytes.len()
}

/// The end of the string literal at `at`, `"..."` or `{id|...|id}`. `None`
/// when none opens here or it never closes.
fn string_end(bytes: &[u8], at: usize) -> Option<usize> {
    match bytes[at] {
        b'"' => {
            let mut end = at + 1;
            while end < bytes.len() {
                match bytes[end] {
                    b'\\' => end += 2,
                    b'"' => return Some(end + 1),
                    _ => end += 1,
                }
            }
            None
        }
        b'{' => {
            let id = bytes[at + 1..].iter().take_while(|byte| byte.is_ascii_lowercase() || **byte == b'_').count();
            let open = at + 1 + id;
            if bytes.get(open) != Some(&b'|') {
                return None;
            }
            let mut close = vec![b'|'];
            close.extend_from_slice(&bytes[at + 1..open]);
            close.push(b'}');
            let body = open + 1;
            let length = bytes[body..].windows(close.len()).position(|window| window == close)?;
            Some(body + length + close.len())
        }
        _ => None,
    }
}

/// The end of the character literal at `at`: `'x'`, `'\n'`, `'\''`, `'\xff'`.
/// `None` for the prime of a type variable, `'a`.
fn character_end(bytes: &[u8], at: usize) -> Option<usize> {
    if bytes[at] != b'\'' {
        return None;
    }
    let first = *bytes.get(at + 1)?;
    let width = match first {
        b'\'' | b'\n' | b'\r' => return None,
        b'\\' => {
            // The escaped byte may be the quote itself.
            let rest = bytes.get(at + 3..)?;
            2 + rest.iter().take(8).position(|byte| *byte == b'\'')?
        }
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    };
    (bytes.get(at + 1 + width) == Some(&b'\'')).then_some(at + width + 2)
}

#[cfg(test)]
mod tests {
    use super::code_text;

    #[test]
    fn comments_are_blank_and_positions_hold() {
        assert_eq!(code_text("let a = 1 (** calls [f x] *)\nlet b"), "let a = 1                   \nlet b");
        assert_eq!(code_text("(* a\n b *) x"), "    \n      x");
        assert_eq!(code_text("(* é *) x"), "         x");
    }

    #[test]
    fn comments_nest_and_their_strings_hide_a_close() {
        assert_eq!(code_text("(* a (* b *) c *) x"), "                  x");
        assert_eq!(code_text(r#"(* "*)" *) x"#), "           x");
        assert_eq!(code_text(r#"(* '"' *) x"#), "          x");
        assert_eq!(code_text("(* don't *) x"), "            x");
        assert_eq!(code_text("(* never closed"), "               ");
    }

    #[test]
    fn strings_keep_only_their_quotes() {
        assert_eq!(code_text(r#"f "a (* b" c"#), r#"f "      " c"#);
        assert_eq!(code_text(r#"f "a\"b" c"#), r#"f "    " c"#);
        assert_eq!(code_text(r#"f {|a "b|} c"#), r#"f "      " c"#);
        assert_eq!(code_text("f {id|a |} b|id} c"), "f \"            \" c");
        assert_eq!(code_text("{ x | y }"), "{ x | y }");
    }

    #[test]
    fn a_character_is_a_constant_and_a_prime_is_a_name() {
        assert_eq!(code_text(r#"f '"' '\'' '\xff' 'é' c"#), "f 0   0    0      0    c");
        assert_eq!(code_text("let x' = g x'' (y : 'a) (z : 'b)"), "let x' = g x'' (y : 'a) (z : 'b)");
    }
}
