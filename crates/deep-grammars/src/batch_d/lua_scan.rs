//! Where the words, numbers, operators, strings and comments of Lua end, and
//! which brackets and blocks belong together. Stateless.

/// What an operator between two values does, from the loosest to the tightest:
/// the precedence of the Lua manual. `^` holds tighter than what stands before
/// a value, all others hold looser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Either,
    Both,
    Compare,
    Or,
    Xor,
    And,
    Shift,
    Concat,
    Plus,
    Times,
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

/// The level of an operator that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"or" => Level::Either,
        b"and" => Level::Both,
        b"==" | b"~=" | b"<" | b">" | b"<=" | b">=" => Level::Compare,
        b"|" => Level::Or,
        b"~" => Level::Xor,
        b"&" => Level::And,
        b"<<" | b">>" => Level::Shift,
        b".." => Level::Concat,
        b"+" | b"-" => Level::Plus,
        b"*" | b"/" | b"//" | b"%" => Level::Times,
        b"^" => Level::Power,
        _ => return None,
    })
}

#[inline]
fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

#[inline]
fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00)
}

#[inline]
fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

#[inline]
fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

#[inline]
fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of the string whose quote is at `start`. It ends in its line, unless
/// a `\` stands before the line does or `\z` skips all that is blank.
fn quoted(src: &[u8], start: usize) -> Option<usize> {
    let quote = at(src, start);
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' if at(src, end + 1) == b'z' => end = past(src, end + 2, is_blank),
            b'\\' if src[end..].starts_with(b"\\\r\n") => end += 3,
            b'\\' => end += 2,
            b'\n' => return None,
            byte if byte == quote => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// The end of `[[ ... ]]` or `[==[ ... ]==]`, and whether it closes. None if
/// no such bracket opens at `start`.
fn long(src: &[u8], start: usize) -> Option<(usize, bool)> {
    if at(src, start) != b'[' {
        return None;
    }
    let open = past(src, start + 1, |byte| byte == b'=');
    if at(src, open) != b'[' {
        return None;
    }
    let level = open - start - 1;
    let mut end = open + 1;
    while end < src.len() {
        end = past(src, end, |byte| byte != b']');
        let close = past(src, (end + 1).min(src.len()), |byte| byte == b'=');
        if close == end + 1 + level && at(src, close) == b']' {
            return Some((close + 1, true));
        }
        end = close.max(end + 1);
    }
    Some((src.len(), false))
}

/// `3.5e-3`, `.5`, `0xA.8p+1`, `2ULL`. The dots of `1..2` belong to no number.
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X');
    let mut dotted = false;
    let mut end = start;
    loop {
        end = past(src, end, in_word);
        let exponent = if hexadecimal { [b'p', b'P'] } else { [b'e', b'E'] };
        match at(src, end) {
            b'-' | b'+' if end > start && exponent.contains(&src[end - 1]) => end += 1,
            b'.' if !dotted && at(src, end + 1) != b'.' => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// Length of the multi-byte operator starting at `start`, or 1 for a single byte.
#[inline]
fn operator_len(src: &[u8], start: usize, first: u8, second: u8) -> usize {
    match (first, second) {
        (b'.', b'.') if at(src, start + 2) == b'.' => 3,
        (b'.', b'.')
        | (b'=', b'=')
        | (b'~', b'=')
        | (b'<', b'=')
        | (b'>', b'=')
        | (b'<', b'<')
        | (b'>', b'>')
        | (b'/', b'/')
        | (b':', b':') => 2,
        _ => 1,
    }
}

/// The token at `start`.
pub fn next(src: &[u8], start: usize) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    let line = |from: usize| past(src, from, |byte| byte != b'\n');
    if start == 0 && src.starts_with(b"\xef\xbb\xbf") {
        return cut(Sort::Blank, 3);
    }
    match (src[start], at(src, start + 1)) {
        (byte, _) if is_blank(byte) => cut(Sort::Blank, past(src, start, is_blank)),
        (b'-', b'-') => cut(Sort::Comment, long(src, start + 2).map_or_else(|| line(start), |(end, _)| end)),
        // `#!/usr/bin/lua`
        (b'#', _) if start == 0 || start == 3 && src.starts_with(b"\xef\xbb\xbf") => cut(Sort::Comment, line(start)),
        (b'"' | b'\'', _) => match quoted(src, start) {
            Some(end) => cut(Sort::Text, end),
            None => cut(Sort::Broken, line(start)),
        },
        (b'[', b'[' | b'=') => match long(src, start) {
            Some((end, true)) => cut(Sort::Text, end),
            Some((end, false)) => cut(Sort::Broken, end),
            None => cut(Sort::Operator, start + 1),
        },
        (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => {
            cut(Sort::Number, number_end(src, start))
        }
        (byte, _) if starts_word(byte) => cut(Sort::Word, past(src, start, in_word)),
        (byte, second) if byte.is_ascii_punctuation() && !matches!(byte, b'\\' | b'!' | b'$' | b'?' | b'@' | b'`') => {
            cut(Sort::Operator, start + operator_len(src, start, byte, second))
        }
        _ => cut(Sort::Other, start + 1),
    }
}

/// The index of the opener of each closer and the other way round: `end` closes
/// `function`, `if`, `while`, `for` and `do`, `until` closes `repeat`. A `then`,
/// an `else` and the `do` of a loop have the word that they continue. What
/// belongs to nothing is its own.
pub fn pairs(src: &[u8], code: &[Raw]) -> Vec<usize> {
    let text = |index: usize| &src[code[index].start..code[index].end];
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let mut open: Vec<usize> = Vec::with_capacity(32);
    // Where in `open` each block stands, and whether its `do` or its `then` is
    // still to come.
    let mut blocks: Vec<(usize, bool)> = Vec::with_capacity(16);
    for index in 0..code.len() {
        if code[index].sort == Sort::Operator {
            let opener: &[u8] = match text(index) {
                b"(" | b"[" | b"{" => {
                    open.push(index);
                    continue;
                }
                b")" => b"(",
                b"]" => b"[",
                b"}" => b"{",
                _ => continue,
            };
            if let Some(last) = open.pop_if(|last| text(*last) == opener) {
                (mates[index], mates[last]) = (last, index);
            }
            continue;
        }
        if code[index].sort != Sort::Word || index > 0 && matches!(text(index - 1), b"." | b":") {
            continue;
        }
        let word = text(index);
        let around: &[u8] = blocks.last().map_or(b"", |(at, _)| text(open[*at]));
        let awaits = blocks.last().is_some_and(|(_, awaits)| *awaits);
        let belongs = match word {
            b"function" | b"repeat" | b"if" | b"while" | b"for" => false,
            b"do" => awaits && matches!(around, b"while" | b"for"),
            b"then" => awaits && around == b"if",
            b"else" | b"elseif" => around == b"if",
            b"until" => around == b"repeat",
            b"end" => !matches!(around, b"" | b"repeat"),
            _ => continue,
        };
        match blocks.last_mut().filter(|_| belongs) {
            Some((at, awaits)) => {
                // Brackets left open before it are not closed after it.
                open.truncate(*at + 1);
                mates[index] = open[*at];
                *awaits = word == b"elseif";
                if matches!(word, b"end" | b"until") {
                    mates[open[*at]] = index;
                    open.pop();
                    blocks.pop();
                }
            }
            None if matches!(word, b"function" | b"repeat" | b"if" | b"while" | b"for" | b"do") => {
                blocks.push((open.len(), matches!(word, b"if" | b"while" | b"for")));
                open.push(index);
            }
            None => {}
        }
    }
    mates
}

#[cfg(test)]
mod tests {
    use super::{next, pairs, Raw, Sort};

    fn code(src: &str) -> Vec<Raw> {
        let (mut found, mut start) = (Vec::new(), 0);
        while start < src.len() {
            let token = next(src.as_bytes(), start);
            start = token.end;
            if token.sort != Sort::Blank {
                found.push(token);
            }
        }
        found
    }

    /// The tokens of `src` that are not blank, with a `!` after broken ones.
    fn cut(src: &str) -> String {
        let found = code(src).into_iter().map(|token| {
            let mark = if matches!(token.sort, Sort::Broken | Sort::Other) { "!" } else { "" };
            format!("{}{mark}", &src[token.start..token.end])
        });
        found.collect::<Vec<String>>().join(" ~ ")
    }

    /// What closes or continues what, as the indices of the tokens.
    fn mates(src: &str) -> Vec<(usize, usize)> {
        let found = pairs(src.as_bytes(), &code(src)).into_iter().enumerate();
        found.filter(|(index, mate)| index > mate).collect()
    }

    #[test]
    fn numbers_keep_their_dots_and_exponents() {
        assert_eq!(cut("3.5e-3 .5 0xA.8p+1 0xe-1 2ULL 1..2 3."), "3.5e-3 ~ .5 ~ 0xA.8p+1 ~ 0xe ~ - ~ 1 ~ 2ULL ~ 1 ~ .. ~ 2 ~ 3.");
    }

    #[test]
    fn long_brackets_close_at_their_own_level() {
        assert_eq!(cut("[==[a]]b]=]c]==] [=a a[[b]]"), "[==[a]]b]=]c]==] ~ [ ~ = ~ a ~ a ~ [[b]]");
        assert_eq!(cut("--[[a\nb]] c --[a\nd [[e\nf"), "--[[a\nb]] ~ c ~ --[a ~ d ~ [[e\nf!");
    }

    #[test]
    fn a_string_ends_in_its_line() {
        assert_eq!(cut("'a\\'b' \"c\\z\n  d\" 'e\\\nf' 'g\nh"), "'a\\'b' ~ \"c\\z\n  d\" ~ 'e\\\nf' ~ 'g! ~ h");
        assert_eq!(cut("#!/usr/bin/lua\n#a"), "#!/usr/bin/lua ~ # ~ a");
    }

    #[test]
    fn an_end_closes_the_block_it_stands_in() {
        // `for` 0, `do` 2, `if` 3, `then` 5, `else` 6, `end` 7, `end` 8.
        assert_eq!(mates("for a do if b then else end end"), [(2, 0), (5, 3), (6, 3), (7, 3), (8, 0)]);
        assert_eq!(mates("repeat do end until a end"), [(2, 1), (3, 0)]);
    }

    #[test]
    fn a_block_closes_the_brackets_left_open_in_it() {
        assert_eq!(mates("function a ( b ( c ) end )"), [(6, 4), (7, 0)]);
        assert_eq!(mates("( if a )"), []);
        assert_eq!(mates("while f ( function ( ) end ) do end"), [(5, 4), (6, 3), (7, 2), (8, 0), (9, 0)]);
    }
}
