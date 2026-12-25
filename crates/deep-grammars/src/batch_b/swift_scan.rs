//! Where the words, numbers, operators, strings and comments of Swift end, and
//! which brackets belong together.
//!
//! The code in a string is code: `"a \(b.c()) d"` is an opening quote, a piece,
//! the tokens of `b.c()` between `\(` and `)`, a piece and a closing quote. A
//! string without any is one token.
//!
//! What an operator does is in the blanks around it: `a - b` has one on both
//! sides, `-b` and `a!` on one.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// An operator that a program declares.
    Own,
    Either,
    Both,
    Compare,
    /// `??`
    Fallback,
    /// `...`, `..<`
    Range,
    Plus,
    Times,
    /// `<<`
    Shift,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    /// Also a line such as `#if DEBUG`.
    Comment,
    Word,
    /// `#selector`, `#expect`
    Macro,
    Number,
    /// A string without code in it, or a regular expression.
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `\(` in a string, and the `)` that closes it.
    Code,
    CodeEnd,
    /// `<A, B<C>>`
    Generics,
    /// A bracket, a dot, a comma and the like, `=` and `->`.
    Mark,
    /// An operator, by the blanks around it.
    Infix,
    Prefix,
    Postfix,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// The level of an operator between two values.
pub fn level(op: &[u8]) -> Level {
    match op {
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"<" | b"<=" | b">" | b">=" | b"==" | b"!=" | b"===" | b"!==" | b"~=" | b".==" | b".!=" => Level::Compare,
        b"??" => Level::Fallback,
        b"..." | b"..<" => Level::Range,
        b"+" | b"-" | b"&+" | b"&-" | b"|" | b"^" => Level::Plus,
        b"*" | b"/" | b"%" | b"&*" | b"&" => Level::Times,
        b"<<" | b">>" | b"&<<" | b"&>>" => Level::Shift,
        _ => Level::Own,
    }
}

/// The string being read: how many `#` stand around it, and what closes it.
#[derive(Clone, Copy)]
struct Quote {
    hashes: usize,
    triple: bool,
}

enum State {
    Text(Quote),
    /// The code in a string, and the `(` open in it.
    Code(u32),
}

/// What ends a piece of a string.
enum Stop {
    Close,
    Code,
    /// The end of the file, or of the line in a string that has only one.
    Never,
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

/// The character at `index` and its length.
fn character(src: &[u8], index: usize) -> (char, usize) {
    let rest = &src[index..src.len().min(index + 4)];
    let valid = match std::str::from_utf8(rest) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(&rest[..error.valid_up_to()]).unwrap_or_default(),
    };
    valid.chars().next().map_or(('\0', 1), |first| (first, first.len_utf8()))
}

/// The length of the operator character at `index`, or 0.
fn operates(src: &[u8], index: usize) -> usize {
    match at(src, index) {
        b'/' | b'=' | b'-' | b'+' | b'!' | b'*' | b'%' | b'<' | b'>' | b'&' | b'|' | b'^' | b'~' | b'?' => 1,
        0x80.. => match character(src, index) {
            (
                '\u{a1}'..='\u{a7}' | '\u{a9}' | '\u{ab}' | '\u{ac}' | '\u{ae}' | '\u{b0}' | '\u{b1}' | '\u{b6}' | '\u{bb}' | '\u{bf}'
                | '\u{d7}' | '\u{f7}' | '\u{2016}' | '\u{2017}' | '\u{2020}'..='\u{2027}' | '\u{2030}'..='\u{203e}'
                | '\u{2041}'..='\u{2053}' | '\u{2055}'..='\u{205e}' | '\u{2190}'..='\u{23ff}' | '\u{2500}'..='\u{2775}'
                | '\u{2794}'..='\u{2bff}' | '\u{2e00}'..='\u{2e7f}' | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3020}' | '\u{3030}',
                length,
            ) => length,
            _ => 0,
        },
        _ => 0,
    }
}

fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00)
}

fn in_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of the word at `start`, which an operator such as `±` ends too.
fn word_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    while in_word(at(src, end)) && operates(src, end) == 0 {
        end += if src[end] < 0x80 { 1 } else { character(src, end).1 };
    }
    end.min(src.len())
}

/// The end of a comment, and comments nest.
fn comment_end(src: &[u8], start: usize) -> usize {
    let (mut depth, mut end) = (0, start);
    while end < src.len() {
        match (src[end], at(src, end + 1)) {
            (b'/', b'*') => (depth, end) = (depth + 1, end + 2),
            (b'*', b'/') => (depth, end) = (depth - 1, end + 2),
            _ => end += 1,
        }
        if depth == 0 {
            return end;
        }
    }
    src.len()
}

impl Quote {
    /// The quote at `start` and its length, if one stands there.
    fn at(src: &[u8], start: usize) -> Option<(Quote, usize)> {
        let hashes = past(src, start, |byte| byte == b'#') - start;
        let open = start + hashes;
        let triple = src[open..].starts_with(b"\"\"\"");
        (at(src, open) == b'"').then_some((Quote { hashes, triple }, hashes + if triple { 3 } else { 1 }))
    }

    /// The length of the closing quote at `index`, or 0.
    fn closes(self, src: &[u8], index: usize) -> usize {
        let quotes = if self.triple { 3 } else { 1 };
        let closed = (0..quotes).all(|step| at(src, index + step) == b'"')
            && (0..self.hashes).all(|step| at(src, index + quotes + step) == b'#');
        if closed { quotes + self.hashes } else { 0 }
    }

    /// True for the backslash of `\n`, or of `\#n` in a string with a `#`.
    fn escapes(self, src: &[u8], index: usize) -> bool {
        src[index] == b'\\' && (0..self.hashes).all(|step| at(src, index + 1 + step) == b'#')
    }

    /// Where the piece of the string that starts at `start` ends.
    fn piece(self, src: &[u8], start: usize) -> (usize, Stop) {
        let mut end = start;
        while end < src.len() {
            if self.escapes(src, end) {
                if at(src, end + 1 + self.hashes) == b'(' {
                    return (end, Stop::Code);
                }
                end += 2 + self.hashes;
            } else if self.closes(src, end) > 0 {
                return (end, Stop::Close);
            } else if src[end] == b'\n' && !self.triple {
                return (end, Stop::Never);
            } else {
                end += 1;
            }
        }
        (src.len(), Stop::Never)
    }
}

/// The end of `/a b/` or `#/a b/#`, if one starts at `start`: it stands on one
/// line, and no blank comes after its first `/` or before its last.
fn regex_end(src: &[u8], start: usize) -> Option<usize> {
    let hashes = past(src, start, |byte| byte == b'#') - start;
    let first = start + hashes + 1;
    if at(src, start + hashes) != b'/' || hashes == 0 && matches!(at(src, first), b' ' | b'\t' | b')' | b',' | b'/' | b'*') {
        return None;
    }
    let (mut end, mut open, mut class) = (first, 0, false);
    while end < src.len() {
        match src[end] {
            b'\n' if hashes == 0 || at(src, first) != b'\n' => return None,
            b'\\' => end += 1,
            b'[' => class = true,
            b']' => class = false,
            b'(' if !class => open += 1,
            b')' if !class && open == 0 && hashes == 0 => return None,
            b')' if !class => open -= 1,
            b'/' if (0..hashes).all(|step| at(src, end + 1 + step) == b'#') => {
                return (hashes > 0 || !matches!(src[end - 1], b' ' | b'\t')).then_some(end + 1 + hashes);
            }
            _ => {}
        }
        end += 1;
    }
    None
}

/// `1_000.5e-3`, `0x1F.8p2`. The dots of `1...2` and `1.max()` belong to no
/// number.
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start + 1) == b'x';
    let (mut dotted, mut end) = (false, start);
    loop {
        end = past(src, end, |byte| byte.is_ascii_alphanumeric() || byte == b'_');
        let exponent = if hexadecimal { b"pP" } else { b"eE" }.contains(&src[end - 1]);
        match at(src, end) {
            b'+' | b'-' if exponent && at(src, end + 1).is_ascii_digit() => end += 1,
            b'.' if !dotted && at(src, end + 1).is_ascii_digit() => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// The end of the line that starts at `start` with a directive. A condition goes
/// on in the next line after `||` and `&&`.
fn directive_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    loop {
        end = past(src, end, |byte| byte != b'\n');
        let line = src[start..end].trim_ascii_end();
        if end == src.len() || !(line.ends_with(b"||") || line.ends_with(b"&&")) {
            return end;
        }
        end += 1;
    }
}

/// The words before which the arguments of a type may end.
fn follows_type(word: &[u8]) -> bool {
    matches!(word, b"where" | b"in" | b"else" | b"as" | b"is" | b"async" | b"throws" | b"rethrows")
}

/// Brackets nested deeper than this are no type.
const DEEPEST: usize = 256;

/// The end of `<A, B<C>>`, if what starts at `start` is no comparison. Only what
/// is declared has bounds: `<T: A>`.
fn generics_end(src: &[u8], start: usize, declares: bool) -> Option<usize> {
    let (mut open, mut end) = (vec![b'>'], start + 1);
    while let Some(close) = open.last().copied() {
        let bounds = declares || open.len() > 1;
        match (at(src, end), at(src, end + 1)) {
            (b'-', b'>') => end += 1,
            (byte, _) if byte == close && end < src.len() => {
                open.pop();
            }
            (b'<', _) if open.len() < DEEPEST => open.push(b'>'),
            (b'(', _) => open.push(b')'),
            (b'[', _) => open.push(b']'),
            (b'/', b'*') => end = comment_end(src, end) - 1,
            (b'/', b'/') => end = past(src, end, |byte| byte != b'\n') - 1,
            (b'=', b'=') if bounds => end += 1,
            (b':', _) if bounds => {}
            (b'&', second) if second != b'&' => {}
            (b'-', second) if second.is_ascii_digit() => {}
            (b'.' | b',' | b'?' | b'!' | b'@' | b'~' | b'`', _) => {}
            (byte, _) if end < src.len() && (is_blank(byte) || in_word(byte)) => {}
            _ => return None,
        }
        end += 1;
    }
    if declares {
        return Some(end);
    }
    let next = past(src, end, |byte| matches!(byte, b' ' | b'\t'));
    let ends = match at(src, next) {
        byte if in_word(byte) => next > end && follows_type(&src[next..word_end(src, next)]),
        byte => !matches!(byte, b'"' | b'#' | b'\\'),
    };
    ends.then_some(end)
}

/// The token of code at `start`. `before` are the last tokens that are neither
/// blank nor comments.
fn token(src: &[u8], start: usize, before: [Option<Raw>; 2], operand: bool) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    let text = |raw: Option<Raw>| raw.map_or(&b""[..], |raw| &src[raw.start..raw.end]);
    let (first, second) = (src[start], at(src, start + 1));
    let named = matches!(text(before[0]), b"func" | b"operator");
    match (first, second) {
        (0xef, 0xbb) if start == 0 => return cut(Sort::Blank, 3),
        _ if is_blank(first) => return cut(Sort::Blank, past(src, start, is_blank)),
        (b'/', b'/') => return cut(Sort::Comment, past(src, start, |byte| byte != b'\n')),
        (b'/', b'*') => return cut(Sort::Comment, comment_end(src, start)),
        (b'#', b'!') if start == 0 => return cut(Sort::Comment, past(src, start, |byte| byte != b'\n')),
        (b'#', b'/') | (b'/', _) if !operand => {
            if let Some(end) = regex_end(src, start) {
                return cut(Sort::Text, end);
            }
        }
        (b'`', _) => {
            let end = past(src, start + 1, |byte| byte != b'`' && byte != b'\n');
            return cut(if at(src, end) == b'`' { Sort::Word } else { Sort::Other }, end + 1);
        }
        (b'.', b'.') => {
            let end = past(src, start, |byte| byte == b'.') + usize::from(src[start..].starts_with(b"..<"));
            return cut(if named { Sort::Word } else { fixity(src, start, end) }, end);
        }
        // `a .== b`
        (b'.', _) if operates(src, start + 1) > 0 && !matches!(second, b'?' | 0x80..) => {
            let end = past(src, start + 1, |byte| matches!(byte, b'=' | b'!' | b'<' | b'>' | b'&' | b'|' | b'^'));
            return cut(if named { Sort::Word } else { fixity(src, start, end) }, end);
        }
        (b'-', b'>') if operates(src, start + 2) == 0 => return cut(Sort::Mark, start + 2),
        _ => {}
    }
    // `a.0.1` picks the first of the first.
    let picks = before[0].is_some_and(|last| last.end == start && src[last.start] == b'.' && last.sort == Sort::Mark);
    if first.is_ascii_digit() {
        return match picks {
            true => cut(Sort::Word, past(src, start, |byte| byte.is_ascii_digit())),
            false => cut(Sort::Number, number_end(src, start)),
        };
    }
    if first == b'#' {
        let end = word_end(src, start + 1);
        return match &src[start + 1..end] {
            b"if" | b"elseif" | b"else" | b"endif" | b"sourceLocation" | b"warning" | b"error" => {
                cut(Sort::Comment, directive_end(src, start))
            }
            b"" => cut(Sort::Other, start + 1),
            _ => cut(Sort::Macro, end),
        };
    }
    if in_word(first) && operates(src, start) == 0 {
        return cut(Sort::Word, word_end(src, start));
    }
    if first == b'<' && !named {
        let [last, earlier] = before;
        let declares = matches!(
            text(earlier),
            b"func" | b"struct" | b"class" | b"enum" | b"actor" | b"extension" | b"typealias" | b"macro" | b"protocol"
        ) || matches!(text(last), b"init" | b"subscript")
            || matches!(text(last), b"?" | b"!") && text(earlier) == b"init";
        // `@A<B> var c`
        let marks = text(earlier) == b"@";
        let touches = last.is_some_and(|last| last.end == start && last.sort == Sort::Word);
        if let Some(end) = (declares || touches).then(|| generics_end(src, start, declares || marks)).flatten() {
            return cut(Sort::Generics, end);
        }
    }
    let mut end = start;
    while let Some(length) = Some(operates(src, end)).filter(|length| *length > 0) {
        // A comment ends an operator.
        if end > start && src[end] == b'/' && matches!(at(src, end + 1), b'/' | b'*') {
            break;
        }
        end += length;
    }
    if end == start {
        return cut(if first.is_ascii_punctuation() && first != b'\'' { Sort::Mark } else { Sort::Other }, start + 1);
    }
    let op = &src[start..end];
    if named {
        // `func ==<T>(...)`
        let generic = op.len() > 1 && text(before[0]) == b"func" && op.ends_with(b"<") && generics_end(src, end - 1, true).is_some();
        return cut(Sort::Word, end - usize::from(generic));
    }
    if op == b"=" {
        return cut(Sort::Mark, end);
    }
    // `a!`, `a?.b`, `a??`
    if matches!(first, b'!' | b'?') && bound_left(src, start) && !matches!(op, b"!=" | b"!==") {
        let fallback = op == b"??" && bound_right(src, end) && at(src, end) != b'.';
        if !fallback {
            return cut(Sort::Postfix, start + 1);
        }
    }
    cut(fixity(src, start, end), end)
}

/// True when a value may end right before `start`.
fn bound_left(src: &[u8], start: usize) -> bool {
    start > 0 && !is_blank(src[start - 1]) && !matches!(src[start - 1], b'(' | b'[' | b'{' | b',' | b';' | b':') && !src[..start].ends_with(b"*/")
}

/// True when a value may start right at `end`.
fn bound_right(src: &[u8], end: usize) -> bool {
    let next = at(src, end);
    end < src.len() && !is_blank(next) && !matches!(next, b')' | b']' | b'}' | b',' | b';' | b':') && !matches!(&src[end..src.len().min(end + 2)], b"//" | b"/*")
}

fn fixity(src: &[u8], start: usize, end: usize) -> Sort {
    let left = bound_left(src, start);
    match (left, bound_right(src, end) && !(left && at(src, end) == b'.')) {
        (true, false) => Sort::Postfix,
        (false, true) => Sort::Prefix,
        _ => Sort::Infix,
    }
}

/// The words after which a value begins.
fn expects(word: &[u8]) -> bool {
    matches!(
        word,
        b"return" | b"in" | b"case" | b"throw" | b"else" | b"where" | b"if" | b"while" | b"guard" | b"switch" | b"try" | b"await" | b"is" | b"as"
    )
}

/// All tokens of `src`, one after the other and without gaps.
pub fn scan(src: &[u8]) -> Vec<Raw> {
    let (mut found, mut states, mut start) = (Vec::<Raw>::new(), vec![State::Code(0)], 0);
    let mut before = [None, None];
    // The last token ends a value.
    let mut operand = false;
    while start < src.len() {
        let next = match states.last_mut() {
            Some(State::Text(quote)) => {
                let quote = *quote;
                let (end, stop) = quote.piece(src, start);
                match stop {
                    _ if end > start => Raw { sort: Sort::Piece, start, end },
                    Stop::Close => {
                        states.pop();
                        operand = true;
                        Raw { sort: Sort::Unquote, start, end: end + quote.closes(src, end) }
                    }
                    Stop::Code => {
                        states.push(State::Code(0));
                        operand = false;
                        Raw { sort: Sort::Code, start, end: end + 2 + quote.hashes }
                    }
                    Stop::Never => {
                        states.pop();
                        continue;
                    }
                }
            }
            state => {
                let mut opened = None;
                let mut next = match Quote::at(src, start) {
                    Some((quote, length)) => match quote.piece(src, start + length) {
                        (end, Stop::Close) => Raw { sort: Sort::Text, start, end: end + quote.closes(src, end) },
                        (_, Stop::Code) => {
                            opened = Some(quote);
                            Raw { sort: Sort::Quote, start, end: start + length }
                        }
                        (end, Stop::Never) => Raw { sort: Sort::Broken, start, end: end.clamp(start + 1, src.len()) },
                    },
                    None => token(src, start, before, operand),
                };
                if let (Some(State::Code(depth)), Sort::Mark) = (state, next.sort) {
                    match src[start] {
                        b'(' => *depth += 1,
                        b')' if *depth > 0 => *depth -= 1,
                        b')' if states.len() > 1 => {
                            states.pop();
                            next.sort = Sort::CodeEnd;
                        }
                        _ => {}
                    }
                }
                states.extend(opened.map(State::Text));
                operand = match next.sort {
                    Sort::Blank | Sort::Comment => operand,
                    Sort::Word => !expects(&src[start..next.end]),
                    Sort::Mark => matches!(src[start], b')' | b']' | b'}'),
                    Sort::Infix | Sort::Prefix | Sort::Quote => false,
                    _ => true,
                };
                next
            }
        };
        start = next.end;
        if !matches!(next.sort, Sort::Blank | Sort::Comment) {
            before = [Some(next), before[0]];
        }
        found.push(next);
    }
    found
}

/// The index of the closer of each opener and the other way round. A bracket
/// that has none is its own.
pub fn pairs(src: &[u8], code: &[Raw]) -> Vec<usize> {
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let mut open: Vec<(usize, u8)> = Vec::new();
    for (index, token) in code.iter().enumerate() {
        let kind = match token.sort {
            Sort::Quote | Sort::Unquote => b'"',
            Sort::Code | Sort::CodeEnd => b'\\',
            Sort::Mark => src[token.start],
            _ => continue,
        };
        let opener = match (token.sort, kind) {
            (Sort::Quote | Sort::Code, _) | (Sort::Mark, b'(' | b'[' | b'{') => {
                open.push((index, kind));
                continue;
            }
            (Sort::Unquote | Sort::CodeEnd, _) => kind,
            (_, b')') => b'(',
            (_, b']') => b'[',
            (_, b'}') => b'{',
            _ => continue,
        };
        // A brace closes what was left open in it; another closer only its own.
        let found = match open.last() {
            Some((_, last)) if *last == opener => Some(open.len() - 1),
            _ if matches!(opener, b'{' | b'\\' | b'"') => open.iter().rposition(|(_, kind)| *kind == opener),
            _ => None,
        };
        if let Some(found) = found {
            (mates[index], mates[open[found].0]) = (open[found].0, index);
            open.truncate(found);
        }
    }
    mates
}
