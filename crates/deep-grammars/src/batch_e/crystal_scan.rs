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

fn tag_close(src: &[u8], mut pos: usize, limit: usize) -> usize {
    while pos < limit {
        match src[pos] {
            b'"' => {
                pos += 1;
                while pos < limit && src[pos] != b'"' {
                    pos += if src[pos] == b'\\' { 2 } else { 1 };
                }
                pos = (pos + 1).min(limit);
            }
            b'%' if at(src, pos + 1) == b'}' => return (pos + 2).min(limit),
            _ => pos += 1,
        }
    }
    limit
}

/// True when the first arm of a macro tag at `start` (right after `{%`) opens
/// a block (`do`, `begin`, `if`, ...) that is still open at its matching
/// `{% else %}`, `{% elsif %}` or `{% end %}`.
pub fn arm_opens_block(src: &[u8], start: usize) -> bool {
    let limit = (start + 4096).min(src.len());
    let mut pos = tag_close(src, start, limit);
    let (mut tag_depth, mut blocks) = (0u32, 0i32);
    let (mut operand, mut after_dot, mut after_abstract) = (false, false, false);
    while pos < limit {
        match src[pos] {
            b if is_blank(b) => pos += 1,
            b'\n' | b';' => {
                (operand, after_dot, after_abstract) = (false, false, false);
                pos += 1;
            }
            b'#' => pos = line_end(src, pos),
            b'"' | b'`' => {
                let quote = src[pos];
                pos += 1;
                while pos < limit && src[pos] != quote {
                    pos += if src[pos] == b'\\' { 2 } else { 1 };
                }
                pos = (pos + 1).min(limit);
                (operand, after_dot, after_abstract) = (true, false, false);
            }
            b'\'' => {
                pos = character_end(src, pos).unwrap_or(pos + 1);
                (operand, after_dot, after_abstract) = (true, false, false);
            }
            b'%' if !operand => {
                if let Some((mut quotes, from)) = percent(src, pos) {
                    pos = match text_stop(&src[..limit], from, &mut quotes, false) {
                        Stop::Close(_, end) | Stop::Code(end) => end,
                        Stop::End => limit,
                    };
                    (operand, after_dot, after_abstract) = (true, false, false);
                } else {
                    (operand, after_dot, after_abstract) = (false, false, false);
                    pos += 1;
                }
            }
            b'{' if at(src, pos + 1) == b'{' => {
                pos = src[pos + 2..limit].windows(2).position(|p| p == b"}}").map_or(limit, |i| pos + 4 + i);
                (operand, after_dot, after_abstract) = (true, false, false);
            }
            b'{' if at(src, pos + 1) == b'%' => {
                match control(src, pos + 2).map(|(w, _)| w) {
                    Some(b"if" | b"unless" | b"for" | b"begin") => tag_depth += 1,
                    Some(b"else" | b"elsif") if tag_depth == 0 => return blocks > 0,
                    Some(b"end") if tag_depth == 0 => return blocks > 0,
                    Some(b"end") => tag_depth -= 1,
                    _ => {}
                }
                pos = tag_close(src, pos + 2, limit);
            }
            b'.' => {
                after_dot = at(src, pos + 1) != b'.';
                (operand, after_abstract) = (false, false);
                pos += 1;
            }
            b':' if at(src, pos + 1) == b':' => {
                (operand, after_dot, after_abstract) = (false, true, false);
                pos += 2;
            }
            b':' if !operand && starts_word(src, pos + 1) => {
                pos = mark_end(src, part_end(src, pos + 1));
                (operand, after_dot, after_abstract) = (true, false, false);
            }
            b'0'..=b'9' => {
                pos = number_end(src, pos);
                (operand, after_dot, after_abstract) = (true, false, false);
            }
            b')' | b']' | b'}' => {
                (operand, after_dot, after_abstract) = (true, false, false);
                pos += 1;
            }
            _ if starts_word(src, pos) => {
                let end = word_end(src, pos);
                let w = &src[pos..end];
                let is_label = at(src, end) == b':' && at(src, end + 1) != b':';
                if is_label {
                    (operand, after_dot, after_abstract) = (false, false, false);
                } else if after_dot {
                    (operand, after_dot, after_abstract) = (true, false, false);
                } else {
                    match w {
                        b"end" => {
                            blocks -= 1;
                            (operand, after_abstract) = (true, false);
                        }
                        b"do" | b"begin" | b"case" | b"class" | b"struct" | b"module" | b"macro" => {
                            blocks += 1;
                            (operand, after_abstract) = (false, false);
                        }
                        b"def" if !after_abstract => {
                            blocks += 1;
                            (operand, after_abstract) = (false, false);
                        }
                        b"if" | b"unless" | b"while" | b"until" if !operand => {
                            blocks += 1;
                            (operand, after_abstract) = (false, false);
                        }
                        b"abstract" => (operand, after_abstract) = (false, true),
                        b"else" | b"elsif" | b"when" | b"then" | b"rescue" | b"ensure" | b"return" | b"break" | b"next" => {
                            (operand, after_abstract) = (false, false);
                        }
                        _ => (operand, after_abstract) = (true, false),
                    }
                }
                pos = end;
            }
            _ => {
                (operand, after_dot, after_abstract) = (false, false, false);
                pos += 1;
            }
        }
    }
    false
}
