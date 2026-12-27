//! Where each OCaml token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! The cuts are those of OCaml's own lexer: a run of operator bytes is one
//! token, `let*`, `[<`, `{<` and `>}` are one token each, comments nest and hold
//! whole texts, and `{id|...|id}` has no escapes. Attributes (`[@...]`) and the
//! `%name` of `let%lwt` say nothing either reader uses, so they are cut as a
//! class of their own that both leave out. The code in `[%name ...]` is code of
//! the file, so only its `%name` is a token.

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// `[@...]`, `[@@...]`, `[%%...]`, `{%%...|...|}`, `%lwt` after a keyword.
    Attribute,
    /// The `%name` of `[%name ...]`, which stands for a value, a pattern or a type.
    Extension,
    /// A name with a small letter.
    Name,
    /// A name with a capital letter: a constructor or a module.
    Upper,
    /// `_`
    Any,
    /// `'a`
    TypeVar,
    /// `` `Name ``
    Tag,
    Number,
    Text,
    Char,
    /// Text or a character that never closes.
    Broken,
    /// A keyword, with the operator of `let*` and `and+`.
    Keyword,
    /// `~name:`
    Label,
    /// `?name:`
    OptLabel,
    /// `~` and `?` before a name or a bracket.
    Mark,
    Open(Bracket),
    Close(Bracket),
    Semicolon,
    /// `;;`
    Stop,
    Comma,
    /// `.`, and the `.%` of an index operator.
    Dot,
    Dots,
    Colon,
    /// `:>`
    Coerce,
    Arrow,
    Bar,
    Hash,
    /// `!` and the operators that stand before their value.
    Prefix,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    List,
    Array,
    Record,
}

/// Cuts one token after the other.
#[derive(Default)]
pub struct Cutter {
    /// What a `%name` is after the last token, if it is no operator there.
    named: Option<Class>,
}

impl Cutter {
    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let named = std::mem::take(&mut self.named);
        if let Some(class) = named.filter(|_| at(src, start) == b'%') {
            let name = run(src, start + 1, is_blank);
            if starts_word(at(src, name)) || class == Class::Extension {
                return (class, dotted_end(src, name));
            }
        }
        let (class, end) = cut(src, start);
        self.named = match class {
            Class::Keyword if extends(&src[start..end]) => Some(Class::Attribute),
            Class::Semicolon => Some(Class::Attribute),
            Class::Open(Bracket::List) if at(src, end) == b'%' => Some(Class::Extension),
            // `let open! %name M`
            Class::Blank | Class::Prefix if &src[start..end] == b"!" || class == Class::Blank => named,
            _ => None,
        };
        (class, end.min(src.len()))
    }
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte >= 0x80
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | b'\n' | b'\x0c' | 0x0b)
}

/// The capital letters of Latin-9 after the first byte that spells them.
fn is_capital(first: u8, second: u8) -> bool {
    match first {
        0xc3 => matches!(second, 0x80..=0x96 | 0x98..=0x9e),
        0xc5 => matches!(second, 0x92 | 0xa0 | 0xb8 | 0xbd),
        _ => first.is_ascii_uppercase(),
    }
}

/// Bytes an operator is made of, after its first.
fn is_operator(byte: u8) -> bool {
    matches!(
        byte,
        b'!' | b'$' | b'%' | b'&' | b'*' | b'+' | b'-' | b'.' | b'/' | b':' | b'<' | b'=' | b'>' | b'?' | b'@' | b'^' | b'|' | b'~'
    )
}

/// Where the bytes that `keep` accepts end.
fn run(src: &[u8], start: usize, keep: impl Fn(u8) -> bool) -> usize {
    src[start.min(src.len())..].iter().position(|byte| !keep(*byte)).map_or(src.len(), |width| start + width)
}

/// `name`, `name.name`.
fn dotted_end(src: &[u8], start: usize) -> usize {
    run(src, start, |byte| is_word(byte) || byte == b'.')
}

fn cut(src: &[u8], start: usize) -> (Class, usize) {
    let (first, second) = (at(src, start), at(src, start + 1));
    let one = start + 1;
    match first {
        _ if is_blank(first) => (Class::Blank, run(src, start, is_blank)),
        0xef if src[start..].starts_with(b"\xef\xbb\xbf") => (Class::Blank, start + 3),
        b'(' if second == b'*' => (Class::Comment, comment_end(src, start)),
        b'(' => (Class::Open(Bracket::Group), one),
        b')' => (Class::Close(Bracket::Group), one),
        b'[' if second == b'@' || (second == b'%' && at(src, start + 2) == b'%') => (Class::Attribute, payload_end(src, start)),
        b'[' if second == b'|' => (Class::Open(Bracket::Array), start + 2),
        // `[<` and `[>` open a type.
        b'[' if matches!(second, b'<' | b'>') => (Class::Open(Bracket::List), start + 2),
        b'[' => (Class::Open(Bracket::List), one),
        b']' => (Class::Close(Bracket::List), one),
        b'{' => record_or_text(src, start),
        b'}' => (Class::Close(Bracket::Record), one),
        b'>' if second == b'}' => (Class::Close(Bracket::Record), start + 2),
        b'|' if second == b']' => (Class::Close(Bracket::Array), start + 2),
        b'"' => text_end(src, start).map_or((Class::Broken, src.len()), |end| (Class::Text, end)),
        b'\'' => character(src, start),
        b'`' => (Class::Tag, name_end(src, raw(src, one))),
        b'0'..=b'9' => (Class::Number, number_end(src, start)),
        b'_' if !is_word(second) && second != b'\'' => (Class::Any, one),
        _ if is_capital(first, second) => (Class::Upper, name_end(src, start)),
        _ if starts_word(first) => word(src, start),
        b'\\' if raw(src, start) != start => (Class::Name, name_end(src, raw(src, start))),
        b';' if second == b';' => (Class::Stop, start + 2),
        b';' => (Class::Semicolon, one),
        b',' => (Class::Comma, one),
        b'.' if second == b'.' => (Class::Dots, start + 2),
        b'.' if is_operator(second) && !matches!(second, b'<' | b'~' | b'.') => (Class::Dot, run(src, one, is_operator)),
        b'.' => (Class::Dot, one),
        b':' => match second {
            b':' | b'=' => (Class::Operator, start + 2),
            b'>' => (Class::Coerce, start + 2),
            _ => (Class::Colon, one),
        },
        b'~' | b'?' => mark(src, start),
        b'#' => hash(src, start),
        _ if is_operator(first) => {
            let end = run(src, start, is_operator);
            let class = match &src[start..end] {
                b"->" => Class::Arrow,
                b"|" => Class::Bar,
                b"!=" => Class::Operator,
                [b'!', ..] => Class::Prefix,
                _ => Class::Operator,
            };
            (class, end)
        }
        _ => (Class::Other, one),
    }
}

/// `{`, `{<`, `{id|...|id}` or `{%name id|...|id}`. `{%%name|...|}` stands for a
/// whole line of a structure, as `[%%name ...]` does.
fn record_or_text(src: &[u8], start: usize) -> (Class, usize) {
    if let Some(end) = quoted_end(src, start) {
        return (Class::Text, end);
    }
    if at(src, start + 1) == b'%' {
        let named = dotted_end(src, run(src, start + 1, |byte| byte == b'%'));
        let id = run(src, named, is_blank);
        if let Some(end) = tail_end(src, id) {
            return (if at(src, start + 2) == b'%' { Class::Attribute } else { Class::Text }, end);
        }
    }
    (Class::Open(Bracket::Record), start + if at(src, start + 1) == b'<' { 2 } else { 1 })
}

/// Past `{id|...|id}`. Text that never closes runs to the end of the file.
fn quoted_end(src: &[u8], start: usize) -> Option<usize> {
    tail_end(src, start + 1)
}

/// Past `id|...|id}`.
fn tail_end(src: &[u8], start: usize) -> Option<usize> {
    let bar = run(src, start, |byte| byte.is_ascii_lowercase() || byte == b'_' || byte >= 0x80);
    if at(src, bar) != b'|' {
        return None;
    }
    let id = &src[start..bar];
    let mut end = bar + 1;
    while end < src.len() {
        if src[end] == b'|' && src[end + 1..].starts_with(id) && at(src, end + 1 + id.len()) == b'}' {
            return Some(end + id.len() + 2);
        }
        end += 1;
    }
    Some(end)
}

/// Past the text that opens at `start`. Its lines may break, and a backslash
/// takes the next byte with it.
fn text_end(src: &[u8], start: usize) -> Option<usize> {
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' => end += 2,
            b'"' => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// A comment, with the comments and the texts in it. One that never closes runs
/// to the end of the file.
fn comment_end(src: &[u8], start: usize) -> usize {
    let (mut end, mut depth) = (start, 0usize);
    while end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'(', b'*') => {
                depth += 1;
                end += 2;
            }
            (b'*', b')') => {
                depth -= 1;
                end += 2;
                if depth == 0 {
                    return end;
                }
            }
            _ => end = inner_end(src, end),
        }
    }
    src.len()
}

/// Past the `]` that closes the `[` at `start`, or the end of the file.
fn payload_end(src: &[u8], start: usize) -> usize {
    let (mut end, mut depth) = (start, 0usize);
    while end < src.len() {
        match src[end] {
            b'[' => {
                depth += 1;
                end += 1;
            }
            b']' => {
                depth -= 1;
                end += 1;
                if depth == 0 {
                    return end;
                }
            }
            b'(' if at(src, end + 1) == b'*' => end = comment_end(src, end),
            _ => end = inner_end(src, end),
        }
    }
    src.len()
}

/// Past the text, the character or the one byte at `start`.
fn inner_end(src: &[u8], start: usize) -> usize {
    match src[start] {
        b'"' => text_end(src, start).unwrap_or(src.len()),
        b'\'' => match character(src, start) {
            (Class::Char, end) => end,
            _ => start + 1,
        },
        b'{' => quoted_end(src, start).unwrap_or(start + 1),
        _ => start + 1,
    }
}

/// `'x'`, `'\n'`, `'\''`, or `'a`.
fn character(src: &[u8], start: usize) -> (Class, usize) {
    let next = at(src, start + 1);
    if next == b'\\' && raw(src, start + 1) == start + 1 {
        // The character after the backslash may be the quote itself.
        let end = run(src, (start + 3).min(src.len()), |byte| !matches!(byte, b'\'' | b'\n' | b'\r'));
        return if at(src, end) == b'\'' { (Class::Char, end + 1) } else { (Class::Broken, end) };
    }
    let width = match next {
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => 1,
    };
    if next != b'\'' && at(src, start + 1 + width) == b'\'' {
        return (Class::Char, start + 2 + width);
    }
    (Class::TypeVar, run(src, raw(src, start + 1), is_word))
}

/// Decimal, `0x`, `0o` or `0b`, `_` between the digits, a fraction that may be
/// empty (`1.`), an exponent, and one letter after it (`3L`).
fn number_end(src: &[u8], start: usize) -> usize {
    let radix = src[start] == b'0' && matches!(at(src, start + 1), b'x' | b'X' | b'o' | b'O' | b'b' | b'B');
    let hex = radix && matches!(src[start + 1], b'x' | b'X');
    let digit = move |byte: u8| byte == b'_' || if hex { byte.is_ascii_hexdigit() } else { byte.is_ascii_digit() };
    let mut end = run(src, if radix { start + 2 } else { start }, digit);
    if at(src, end) == b'.' && at(src, end + 1) != b'.' && (!radix || hex) {
        end = run(src, end + 1, digit);
    }
    if if hex { matches!(at(src, end), b'p' | b'P') } else { !radix && matches!(at(src, end), b'e' | b'E') } {
        let sign = usize::from(matches!(at(src, end + 1), b'+' | b'-'));
        if at(src, end + 1 + sign).is_ascii_digit() {
            end = run(src, end + 1 + sign, |byte| byte.is_ascii_digit() || byte == b'_');
        }
    }
    if at(src, end).is_ascii_alphabetic() && !is_word(at(src, end + 1)) {
        end += 1;
    }
    end
}

/// Where the word starts that `\#` at `start` makes a name: `\#let`.
fn raw(src: &[u8], start: usize) -> usize {
    let named = at(src, start) == b'\\' && at(src, start + 1) == b'#' && starts_word(at(src, start + 2));
    start + if named { 2 } else { 0 }
}

/// A name takes every `'` after its first byte.
fn name_end(src: &[u8], start: usize) -> usize {
    run(src, start, |byte| is_word(byte) || byte == b'\'')
}

/// A name or a keyword, which `let` and `and` may go on with an operator.
fn word(src: &[u8], start: usize) -> (Class, usize) {
    let end = name_end(src, start);
    let text = &src[start..end];
    if !is_keyword(text) {
        return (Class::Name, end);
    }
    if matches!(text, b"let" | b"and") && matches!(at(src, end), b'$' | b'&' | b'*' | b'+' | b'-' | b'/' | b'<' | b'=' | b'>' | b'@' | b'^' | b'|') {
        return (Class::Keyword, run(src, end, is_operator));
    }
    (Class::Keyword, end)
}

/// `~name:`, `?name:`, the sign alone before a name or a bracket, or an operator.
fn mark(src: &[u8], start: usize) -> (Class, usize) {
    let name = raw(src, start + 1);
    let next = at(src, name);
    if (starts_word(next) && !is_capital(next, at(src, name + 1))) || name != start + 1 {
        let end = name_end(src, name);
        if at(src, end) == b':' {
            return (if src[start] == b'~' { Class::Label } else { Class::OptLabel }, end + 1);
        }
        return (Class::Mark, start + 1);
    }
    let end = run(src, start, is_operator);
    (if end == start + 1 { Class::Mark } else { Class::Prefix }, end)
}

/// `#`, the operators that start with it, or a line that only tools read:
/// `#!/usr/bin/env ocaml`, `# 12 "file.ml"`.
fn hash(src: &[u8], start: usize) -> (Class, usize) {
    let first = start == 0 || src[start - 1] == b'\n';
    let next = at(src, run(src, start + 1, |byte| matches!(byte, b' ' | b'\t')));
    if first && (next.is_ascii_digit() || (start == 0 && next == b'!')) {
        return (Class::Comment, run(src, start, |byte| byte != b'\n'));
    }
    let end = run(src, start + 1, |byte| byte == b'#' || is_operator(byte));
    (if end == start + 1 { Class::Hash } else { Class::Operator }, end)
}

/// A word that no name can be.
pub fn is_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"and" | b"as" | b"assert" | b"asr" | b"begin" | b"class" | b"constraint" | b"do" | b"done" | b"downto" | b"else"
            | b"end" | b"exception" | b"external" | b"false" | b"for" | b"fun" | b"function" | b"functor" | b"if" | b"in"
            | b"include" | b"inherit" | b"initializer" | b"land" | b"lazy" | b"let" | b"lor" | b"lsl" | b"lsr" | b"lxor"
            | b"match" | b"method" | b"mod" | b"module" | b"mutable" | b"new" | b"nonrec" | b"object" | b"of" | b"open"
            | b"or" | b"private" | b"rec" | b"sig" | b"struct" | b"then" | b"to" | b"true" | b"try" | b"type" | b"val"
            | b"virtual" | b"when" | b"while" | b"with"
    )
}

/// The keywords that stand between two values.
pub fn is_word_operator(word: &[u8]) -> bool {
    matches!(word, b"asr" | b"land" | b"lor" | b"lsl" | b"lsr" | b"lxor" | b"mod" | b"or")
}

/// The keywords that take an extension name with no blank between: `let%lwt`.
fn extends(word: &[u8]) -> bool {
    word.starts_with(b"let")
        || word.starts_with(b"and")
        || matches!(
            word,
            b"assert" | b"begin" | b"class" | b"exception" | b"external" | b"for" | b"fun" | b"function" | b"if" | b"include"
                | b"lazy" | b"match" | b"method" | b"module" | b"new" | b"object" | b"open" | b"sig" | b"struct" | b"try"
                | b"type" | b"val" | b"while"
        )
}

#[cfg(test)]
mod tests {
    use super::Class::*;
    use super::*;

    /// The tokens of `src`, blanks left out.
    fn cuts(src: &str) -> Vec<(Class, &str)> {
        let (mut cutter, mut start, mut out) = (Cutter::default(), 0, Vec::new());
        while start < src.len() {
            let (class, end) = cutter.next(src.as_bytes(), start);
            assert!(end > start && end <= src.len(), "no step at {start} of {src:?}");
            if class != Blank {
                out.push((class, &src[start..end]));
            }
            start = end;
        }
        out
    }

    fn classes(src: &str) -> Vec<Class> {
        cuts(src).into_iter().map(|cut| cut.0).collect()
    }

    #[test]
    fn a_comment_holds_comments_and_texts() {
        assert_eq!(cuts("(* a (* b *) \"*)\" '\"' don't {|*)|} *) x"), [
            (Comment, "(* a (* b *) \"*)\" '\"' don't {|*)|} *)"),
            (Name, "x")
        ]);
        assert_eq!(classes("(* never"), [Comment]);
    }

    #[test]
    fn texts_run_over_lines_and_quoted_ones_have_no_escapes() {
        assert_eq!(cuts("\"a\\\"\nb\" {|a\\|} {id|a|b|id}"), [(Text, "\"a\\\"\nb\""), (Text, "{|a\\|}"), (Text, "{id|a|b|id}")]);
        assert_eq!(cuts("x \"never"), [(Name, "x"), (Broken, "\"never")]);
        assert_eq!(classes("{%sql|select 1|} {%%sql x|a|x} {\u{e0}|a|\u{e0}}"), [Text, Attribute, Text]);
    }

    #[test]
    fn a_quote_starts_a_character_or_a_type_variable() {
        assert_eq!(cuts(r"'x' '\'' '\123' 'é' 'a x'"), [
            (Char, "'x'"),
            (Char, r"'\''"),
            (Char, r"'\123'"),
            (Char, "'é'"),
            (TypeVar, "'a"),
            (Name, "x'")
        ]);
        assert_eq!(cuts("'\\n\nx"), [(Broken, "'\\n"), (Name, "x")]);
    }

    #[test]
    fn numbers_take_their_fraction_exponent_and_letter() {
        assert_eq!(classes("1 1_000 0x1F 1. 2.e3 0x1p-3 3L 1.5e+9"), [Number; 8]);
        assert_eq!(classes("0..9"), [Number, Dots, Number]);
    }

    #[test]
    fn attributes_and_the_name_of_an_extended_word_stand_apart() {
        assert_eq!(cuts("let%lwt x = [%e y] [@@a \"]\"] ;%lwt"), [
            (Keyword, "let"),
            (Attribute, "%lwt"),
            (Name, "x"),
            (Operator, "="),
            (Open(Bracket::List), "["),
            (Extension, "%e"),
            (Name, "y"),
            (Close(Bracket::List), "]"),
            (Attribute, "[@@a \"]\"]"),
            (Semicolon, ";"),
            (Attribute, "%lwt")
        ]);
        assert_eq!(classes("a %b"), [Name, Operator, Name]);
        assert_eq!(cuts("open! %ext M"), [(Keyword, "open"), (Prefix, "!"), (Attribute, "%ext"), (Upper, "M")]);
    }

    #[test]
    fn a_name_may_be_a_keyword_or_have_an_accent() {
        assert_eq!(cuts("\\#let ~\\#rec ?\\#in:x '\\#a `\\#of \u{c9}t \u{e9}t"), [
            (Name, "\\#let"),
            (Mark, "~"),
            (Name, "\\#rec"),
            (OptLabel, "?\\#in:"),
            (Name, "x"),
            (TypeVar, "'\\#a"),
            (Tag, "`\\#of"),
            (Upper, "\u{c9}t"),
            (Name, "\u{e9}t")
        ]);
    }

    #[test]
    fn a_run_of_operator_bytes_is_one_token() {
        assert_eq!(cuts("a >>= b := !c |> ~-d <- e##f"), [
            (Name, "a"),
            (Operator, ">>="),
            (Name, "b"),
            (Operator, ":="),
            (Prefix, "!"),
            (Name, "c"),
            (Operator, "|>"),
            (Prefix, "~-"),
            (Name, "d"),
            (Operator, "<-"),
            (Name, "e"),
            (Operator, "##"),
            (Name, "f")
        ]);
        assert_eq!(cuts("let* x and+ y"), [(Keyword, "let*"), (Name, "x"), (Keyword, "and+"), (Name, "y")]);
        assert_eq!(classes("a -> b | c :> d : e :: f"), [Name, Arrow, Name, Bar, Name, Coerce, Name, Colon, Name, Operator, Name]);
    }

    #[test]
    fn labels_hold_their_name_and_colon() {
        assert_eq!(cuts("~f:x ?g:y ~h ?(i) ?j"), [
            (Label, "~f:"),
            (Name, "x"),
            (OptLabel, "?g:"),
            (Name, "y"),
            (Mark, "~"),
            (Name, "h"),
            (Mark, "?"),
            (Open(Bracket::Group), "("),
            (Name, "i"),
            (Close(Bracket::Group), ")"),
            (Mark, "?"),
            (Name, "j")
        ]);
    }

    #[test]
    fn brackets_of_two_bytes_are_one_token() {
        assert_eq!(cuts("[| x |] {< y >} [> `A ] t.%(i)"), [
            (Open(Bracket::Array), "[|"),
            (Name, "x"),
            (Close(Bracket::Array), "|]"),
            (Open(Bracket::Record), "{<"),
            (Name, "y"),
            (Close(Bracket::Record), ">}"),
            (Open(Bracket::List), "[>"),
            (Tag, "`A"),
            (Close(Bracket::List), "]"),
            (Name, "t"),
            (Dot, ".%"),
            (Open(Bracket::Group), "("),
            (Name, "i"),
            (Close(Bracket::Group), ")")
        ]);
    }

    #[test]
    fn a_hash_calls_a_method_or_starts_a_line_for_tools() {
        assert_eq!(classes("#!/usr/bin/env ocaml\n# 12 \"a.ml\"\n#use \"x\";;\no#m"), [
            Comment, Comment, Hash, Name, Text, Stop, Name, Hash, Name
        ]);
    }

    #[test]
    fn every_input_is_cut_to_its_end() {
        for src in ["'", "'\\", "\"\\", "{%", "{a", "[%", "(*", "~", "?", "`", "\\", "0x", "\u{e9}", "\0", "#", "{%a", "'\u{e9}"] {
            cuts(src);
        }
    }
}
