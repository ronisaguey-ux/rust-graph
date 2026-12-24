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

/// OCaml's reserved words, none of which is a callee or an argument.
pub(super) fn is_reserved(word: &str) -> bool {
    matches!(
        word,
        "and" | "as" | "assert" | "asr" | "begin" | "class" | "constraint" | "do" | "done" | "downto" | "else" | "end"
            | "exception" | "external" | "for" | "fun" | "function" | "functor" | "if" | "in" | "include" | "inherit"
            | "initializer" | "land" | "lazy" | "let" | "lor" | "lsl" | "lsr" | "lxor" | "match" | "method" | "mod"
            | "module" | "mutable" | "new" | "nonrec" | "object" | "of" | "open" | "or" | "private" | "rec" | "sig"
            | "struct" | "then" | "to" | "try" | "type" | "val" | "virtual" | "when" | "while" | "with"
    )
}

/// What one call's argument list may name before the reader stops.
const MAX_ARGUMENT_ATOMS: usize = 64;

/// The atoms applied to the callee that ends at `at` in `code`: `f x (g 1) ~y`
/// gives `x g 0 y`, a name as written and a constant as `0`, which a bracket
/// that names nothing, `(fun () -> ())`, is as well. An application
/// runs over line ends and stops at an operator, a separator, a reserved word
/// or the bracket that holds it; inside a bracketed argument everything counts.
pub(super) fn argument_atoms(code: &str, at: usize) -> Vec<&str> {
    let bytes = code.as_bytes();
    let mut atoms = Vec::new();
    let mut depth = 0usize;
    let mut named = 0usize;
    let mut at = at;
    while at < bytes.len() && atoms.len() < MAX_ARGUMENT_ATOMS {
        let byte = bytes[at];
        if byte.is_ascii_digit() || byte == b'"' {
            let quote = byte == b'"';
            at += 1;
            while at < bytes.len() && if quote { bytes[at] != b'"' } else { is_word(bytes[at]) || bytes[at] == b'.' } {
                at += 1;
            }
            at += usize::from(quote);
            atoms.push("0");
        } else if is_word(byte) {
            let start = at;
            while at < bytes.len()
                && (is_word(bytes[at])
                    || bytes[at] == b'\''
                    || (bytes[at] == b'.' && bytes.get(at + 1).is_some_and(|next| is_word(*next))))
            {
                at += 1;
            }
            let word = &code[start..at];
            if !is_reserved(word) {
                atoms.push(word);
            } else if depth == 0 {
                break;
            }
        } else {
            match byte {
                b'(' | b'[' | b'{' => {
                    if depth == 0 {
                        named = atoms.len();
                    }
                    depth += 1;
                }
                b')' | b']' | b'}' if depth == 0 => break,
                b')' | b']' | b'}' => {
                    depth -= 1;
                    if depth == 0 && atoms.len() == named {
                        atoms.push("0");
                    }
                }
                // `~f`, `~f:x`, `?x`, `!r` and `` `Tag `` are arguments too.
                b'~' | b'?' | b'!' | b'`' => {}
                b':' if atoms.last().is_some_and(|_| labels(bytes, at)) => {}
                _ if byte.is_ascii_whitespace() || depth > 0 => {}
                _ => break,
            }
            at += 1;
        }
    }
    atoms
}

/// Whether the name at `at` can be a callee: it is neither an argument of the
/// application before it (`x` in `f x (g y)`) nor the name of an attribute or
/// extension node (`[@@deprecated "..."]`, `match%lwt e with`).
pub(super) fn is_callee(code: &str, at: usize) -> bool {
    let bytes = code.as_bytes();
    if at > 0 && matches!(bytes[at - 1], b'@' | b'%') {
        let sigils = bytes[..at].iter().rev().take_while(|byte| matches!(**byte, b'@' | b'%')).count();
        let before = bytes[..at - sigils].last().copied().unwrap_or(b' ');
        return before != b'[' && !is_reserved(word_before(code, at - sigils));
    }
    let mut end = at;
    while end > 0 && (bytes[end - 1].is_ascii_whitespace() || matches!(bytes[end - 1], b'~' | b'?' | b'!' | b'`')) {
        end -= 1;
    }
    match bytes[..end].last() {
        None => true,
        Some(b')' | b']' | b'}' | b'"') => false,
        Some(b':') => !labels(bytes, end - 1),
        Some(byte) if is_word(*byte) || *byte == b'\'' => is_reserved(word_before(code, end)),
        Some(_) => true,
    }
}

/// The last line, counted from 1, of the declaration that starts on line `at`
/// of `lines`: the code indented below it. At the margin only an item keyword
/// starts something new, for a match arm may stand there too.
pub(super) fn declaration_end(lines: &[&str], at: usize) -> usize {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let margin = indent(lines[at - 1]);
    let mut end = at;
    for (index, line) in lines.iter().enumerate().skip(at) {
        let code = line.trim();
        if code.is_empty() {
            continue;
        }
        let word = &code[..code.bytes().position(|byte| !is_word(byte)).unwrap_or(code.len())];
        let ends = match indent(line).cmp(&margin) {
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Greater => false,
            std::cmp::Ordering::Equal if margin == 0 => {
                code.starts_with(";;")
                    || matches!(
                        word,
                        "let" | "and" | "type" | "module" | "val" | "external" | "exception" | "open" | "include" | "class"
                    )
            }
            std::cmp::Ordering::Equal => !word.is_empty() || code.starts_with(['(', '!', '[', '"']),
        };
        if ends {
            break;
        }
        end = index + 1;
    }
    end
}

/// The word that ends at `end`, empty when none does.
fn word_before(code: &str, end: usize) -> &str {
    let start = code.as_bytes()[..end].iter().rposition(|byte| !is_word(*byte) && *byte != b'\'');
    &code[start.map_or(0, |start| start + 1)..end]
}

/// Whether the `:` at `at` closes a label, `~name:` or `?name:`.
fn labels(bytes: &[u8], at: usize) -> bool {
    let name = bytes[..at].iter().rposition(|byte| !is_word(*byte) && *byte != b'\'');
    name.is_some_and(|sigil| sigil + 1 < at && matches!(bytes[sigil], b'~' | b'?'))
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
    use super::{argument_atoms, code_text, declaration_end, is_callee};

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

    fn arguments(code: &str) -> Vec<&str> {
        argument_atoms(code, code.find(' ').unwrap_or(code.len()))
    }

    #[test]
    fn arguments_are_the_atoms_applied_to_the_callee() {
        assert_eq!(arguments("ref true"), ["true"]);
        assert_eq!(arguments("ref (fun () -> ()) x"), ["0", "x"]);
        assert_eq!(arguments("f x (g 1 y) M.z ; h"), ["x", "g", "0", "y", "M.z"]);
        assert_eq!(arguments("f ~cmp ~key:k ?limit:3 !r `Tag -> e"), ["cmp", "key", "k", "limit", "0", "r", "Tag"]);
        assert_eq!(arguments("f \"   \" a' |> g"), ["0", "a'"]);
    }

    #[test]
    fn an_application_ends_where_ocaml_ends_it() {
        assert_eq!(arguments("room a x then ()"), ["a", "x"]);
        assert_eq!(arguments("split l in (x, y)"), ["l"]);
        assert_eq!(arguments("f a\n  b + c"), ["a", "b"]);
        assert_eq!(arguments("f (fun x -> x :: l) y) z"), ["x", "x", "l", "y"]);
        assert_eq!(arguments("f : int"), [""; 0]);
    }

    #[test]
    fn an_argument_is_no_callee() {
        let callee = |code: &str| is_callee(code, code.find("it ").unwrap_or(0));
        assert!(callee("it x") && callee("then it x") && callee("(it x)") && callee("a + it x"));
        assert!(!callee("f it (g y)") && !callee("f (a) it (b)") && !callee("f ~key:it (b)") && !callee("f !it (b)"));
        assert!(!callee("[@@it \" \"]") && !callee("match%it e with"));
    }

    #[test]
    fn a_declaration_ends_with_its_indentation() {
        let nested = ["let f x =", "  let s = g x in", "  h s;", "", "  s", "let k = 1"];
        assert_eq!((declaration_end(&nested, 1), declaration_end(&nested, 2), declaration_end(&nested, 6)), (5, 2, 6));
        let arms = ["let f = function", "| A -> 1", "| B -> 2", "", "type t = A | B"];
        assert_eq!(declaration_end(&arms, 1), 3);
    }
}
