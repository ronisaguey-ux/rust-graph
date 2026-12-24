//! Where the words, numbers, operators and strings of Crystal end. Stateless.

/// What an operator between two values does, from the loosest to the tightest.
/// Ruby shares the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The `and`, `or` and `in` of Ruby.
    Words,
    /// `=`, `+=`, `||=`
    Assign,
    /// `=>`
    Pair,
    /// The `->` of a type.
    Arrow,
    Range,
    Or,
    And,
    Equal,
    Compare,
    /// `|`, `^`
    Either,
    /// `&`
    Both,
    Shift,
    Plus,
    Times,
    Power,
}

/// The operators that stand between two values, the longer ones first.
const INFIX: [(&[u8], Level); 47] = [
    (b"&**", Level::Power),
    (b"<=>", Level::Compare),
    (b"===", Level::Equal),
    (b"**=", Level::Assign),
    (b"//=", Level::Assign),
    (b"<<=", Level::Assign),
    (b">>=", Level::Assign),
    (b"&&=", Level::Assign),
    (b"||=", Level::Assign),
    (b"&+=", Level::Assign),
    (b"&-=", Level::Assign),
    (b"&*=", Level::Assign),
    (b"==", Level::Equal),
    (b"!=", Level::Equal),
    (b"=~", Level::Equal),
    (b"!~", Level::Equal),
    (b"<=", Level::Compare),
    (b">=", Level::Compare),
    (b"&&", Level::And),
    (b"||", Level::Or),
    (b"**", Level::Power),
    (b"//", Level::Times),
    (b"<<", Level::Shift),
    (b">>", Level::Shift),
    (b"=>", Level::Pair),
    (b"+=", Level::Assign),
    (b"-=", Level::Assign),
    (b"*=", Level::Assign),
    (b"/=", Level::Assign),
    (b"%=", Level::Assign),
    (b"&=", Level::Assign),
    (b"|=", Level::Assign),
    (b"^=", Level::Assign),
    (b"&+", Level::Plus),
    (b"&-", Level::Plus),
    (b"&*", Level::Times),
    (b"=", Level::Assign),
    (b"<", Level::Compare),
    (b">", Level::Compare),
    (b"+", Level::Plus),
    (b"-", Level::Plus),
    (b"*", Level::Times),
    (b"/", Level::Times),
    (b"%", Level::Times),
    (b"&", Level::Both),
    (b"|", Level::Either),
    (b"^", Level::Either),
];

pub fn infix(src: &[u8], start: usize) -> Option<(Level, usize)> {
    let rest = src.get(start..)?;
    INFIX.iter().find(|(text, _)| rest.starts_with(text)).map(|(text, level)| (*level, start + text.len()))
}

/// One past the operator a method may be named: `def []=(key, value)`.
pub fn operator_name(src: &[u8], start: usize) -> Option<usize> {
    let rest = src.get(start..)?;
    for text in [&b"[]="[..], b"[]?", b"[]", b"!~", b"!=", b"!", b"~", b"`"] {
        if rest.starts_with(text) {
            return Some(start + text.len());
        }
    }
    let named = |(text, level): &&(&[u8], Level)| *level != Level::Assign && *level != Level::Pair && rest.starts_with(text);
    INFIX.iter().find(named).map(|(text, _)| start + text.len()).filter(|_| !rest.starts_with(b"&&") && !rest.starts_with(b"||"))
}

pub fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

pub fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | 0x0c)
}

pub fn starts_word(src: &[u8], start: usize) -> bool {
    let byte = at(src, start);
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

/// One past the letters and digits at `start`.
pub fn part_end(src: &[u8], start: usize) -> usize {
    let word = |byte: &&u8| byte.is_ascii_alphanumeric() || **byte == b'_' || **byte >= 0x80;
    start + src[start.min(src.len())..].iter().take_while(word).count()
}

/// One past the `?` or the `!` a name may end with.
pub fn mark_end(src: &[u8], end: usize) -> usize {
    end + usize::from(matches!(at(src, end), b'?' | b'!') && at(src, end + 1) != b'=')
}

/// One past the name at `start`. The `?` after a constant is not in its name.
pub fn word_end(src: &[u8], start: usize) -> usize {
    let end = part_end(src, start);
    if at(src, start).is_ascii_uppercase() { end } else { mark_end(src, end) }
}

/// Past blanks, and past a line break with a `\` before it.
pub fn blanks_end(src: &[u8], mut start: usize) -> usize {
    loop {
        match (at(src, start), at(src, start + 1), at(src, start + 2)) {
            (byte, ..) if is_blank(byte) => start += 1,
            (b'\\', b'\n', _) => start += 2,
            (b'\\', b'\r', b'\n') => start += 3,
            _ => return start,
        }
    }
}

/// The word that follows on the same line.
pub fn next_word(src: &[u8], start: usize) -> &[u8] {
    let start = blanks_end(src, start);
    if starts_word(src, start) { &src[start..word_end(src, start)] } else { b"" }
}

pub fn line_end(src: &[u8], start: usize) -> usize {
    src[start..].iter().position(|byte| *byte == b'\n').map_or(src.len(), |found| start + found)
}

/// Where the code after `start` begins: blanks, comments and line breaks are
/// passed.
pub fn next_code(src: &[u8], mut start: usize) -> usize {
    loop {
        match at(src, start) {
            b'#' => start = line_end(src, start),
            byte if is_blank(byte) || byte == b'\n' => start += 1,
            _ => return start,
        }
    }
}

/// One past the number at `start`: `0xff_u8`, `1_000.5e-3_f32`.
pub fn number_end(src: &[u8], start: usize) -> usize {
    let mut end = part_end(src, start);
    if at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'b' | b'o') {
        return end;
    }
    if at(src, end) == b'.' && at(src, end + 1).is_ascii_digit() {
        end = part_end(src, end + 1);
    }
    if matches!(at(src, end - 1), b'e' | b'E') && matches!(at(src, end), b'+' | b'-') && at(src, end + 1).is_ascii_digit() {
        end = part_end(src, end + 1);
    }
    end
}

/// One past the character at `start`: `'a'`, `'\''`, `'\u{1F600}'`.
pub fn character_end(src: &[u8], start: usize) -> Option<usize> {
    let mut end = start + 1;
    end += if at(src, end) == b'\\' { 2 } else { 1 };
    let close = src.get(end..)?.iter().take(12).position(|byte| matches!(byte, b'\'' | b'\n'))?;
    (src[end + close] == b'\'').then_some(end + close + 1)
}

/// How a string is written: what closes it and what it may hold.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Quotes {
    pub open: u8,
    pub close: u8,
    /// `#{...}` is code.
    pub code: bool,
    /// `\` takes the next character with it.
    pub escapes: bool,
    /// The word on the line that ends a heredoc.
    pub heredoc: Option<Vec<u8>>,
    /// How many of `open` wait for their `close`.
    pub depth: u32,
}

impl Quotes {
    pub fn same(quote: u8) -> Quotes {
        Quotes { open: quote, close: quote, code: true, escapes: true, heredoc: None, depth: 0 }
    }
}

/// What a string that opens with `%` is, and one past what opens it:
/// `%(`, `%w[`, `%r{`.
pub fn percent(src: &[u8], start: usize) -> Option<(Quotes, usize)> {
    let kind = at(src, start + 1);
    let named = matches!(kind, b'q' | b'Q' | b'w' | b'W' | b'i' | b'I' | b'r' | b'x');
    let end = start + if named { 2 } else { 1 };
    let open = at(src, end);
    let close = match open {
        b'(' => b')',
        b'[' => b']',
        b'{' => b'}',
        b'<' => b'>',
        b'|' => b'|',
        _ => return None,
    };
    let raw = matches!(kind, b'q' | b'w' | b'i');
    Some((Quotes { open, close, code: !raw, escapes: !raw, heredoc: None, depth: 0 }, end + 1))
}

/// The word that ends the heredoc at `start`, and one past what names it:
/// `<<-TEXT`, `<<-'TEXT'`.
pub fn heredoc(src: &[u8], start: usize) -> Option<(Quotes, usize)> {
    if !src[start..].starts_with(b"<<-") {
        return None;
    }
    let raw = at(src, start + 3) == b'\'';
    let from = start + 3 + usize::from(raw);
    let end = if raw { from + src[from..].iter().position(|byte| matches!(byte, b'\'' | b'\n'))? } else { part_end(src, from) };
    if end == from || (raw && at(src, end) != b'\'') || (!raw && !starts_word(src, from)) {
        return None;
    }
    let word = Some(src[from..end].to_vec());
    let quotes = Quotes { open: 0, close: 0, code: !raw, escapes: !raw, heredoc: word, depth: 0 };
    Some((quotes, end + usize::from(raw)))
}

/// What ends a stretch of string text.
#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    /// The closing delimiter, from where to where.
    Close(usize, usize),
    /// `#{`, or the `{{` of a macro.
    Code(usize),
    End,
}

/// Where the text from `start` on stops. `macros` is set where `{{` is code.
pub fn text_stop(src: &[u8], start: usize, quotes: &mut Quotes, macros: bool) -> Stop {
    let mut end = start;
    while end < src.len() {
        let byte = src[end];
        if let Some(word) = quotes.heredoc.as_ref().filter(|_| end == 0 || src[end - 1] == b'\n') {
            let from = blanks_end(src, end);
            let to = from + word.len();
            if src[from..].starts_with(word) && matches!(at(src, to), b'\n' | b'\r' | 0) {
                return Stop::Close(end, to);
            }
        }
        match byte {
            b'\\' if quotes.escapes => end += 1,
            b'#' if quotes.code && at(src, end + 1) == b'{' => return Stop::Code(end),
            b'{' if macros && at(src, end + 1) == b'{' => return Stop::Code(end),
            _ if quotes.heredoc.is_some() => {}
            _ if byte == quotes.close => {
                if quotes.depth == 0 {
                    return Stop::Close(end, end + 1);
                }
                quotes.depth -= 1;
            }
            _ if byte == quotes.open => quotes.depth += 1,
            _ => {}
        }
        end += 1;
    }
    Stop::End
}

/// The control word a macro tag starts with, and one past it: the `if` of
/// `{% if a %}`. A tag that holds a whole `if ... end` has none.
pub fn control(src: &[u8], start: usize) -> Option<(&[u8], usize)> {
    let from = next_code(src, start);
    let end = part_end(src, from);
    match &src[from..end] {
        b"else" | b"end" | b"elsif" | b"for" => Some((&src[from..end], end)),
        b"verbatim" if next_word(src, end) == b"do" => Some((b"begin", blanks_end(src, end) + 2)),
        b"if" | b"unless" | b"begin" => {
            let close = src[end..].windows(2).position(|pair| pair == b"%}").map_or(src.len(), |found| end + found);
            let body = src[end..close].trim_ascii_end();
            let whole = body.ends_with(b"end") && body.iter().rev().nth(3).is_some_and(|byte| byte.is_ascii_whitespace());
            (!whole).then_some((&src[from..end], end))
        }
        _ => None,
    }
}

/// Where the `{% end %}` stands that closes the tag the code at `start` is in.
pub fn tag_end(src: &[u8], start: usize) -> usize {
    let (mut depth, mut end) = (0u32, start);
    while let Some(found) = src[end..].windows(2).position(|pair| pair == b"{%") {
        end += found;
        match control(src, end + 2).map(|(word, _)| word) {
            Some(b"end") if depth == 0 => return end - usize::from(end > start && src[end - 1] == b'\\'),
            Some(b"end") => depth -= 1,
            Some(b"if" | b"unless" | b"for" | b"begin") => depth += 1,
            _ => {}
        }
        end += 2;
    }
    src.len()
}
