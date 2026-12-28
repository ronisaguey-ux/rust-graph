//! Where the words, numbers, operators, strings and comments of PHP end, which
//! brackets belong together, and what of a file is no PHP at all.
//!
//! The code in a string is code: `"a {$b->c()} d"` is an opening quote, a
//! piece, the tokens of `$b->c()` between `{` and `}`, a piece and a closing
//! quote. A string without any is one token. What stands outside `<?php` and
//! `?>` is markup.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// `and`, `or`, `xor`: looser than `=`.
    Late,
    /// `??`, `?:`
    Null,
    Either,
    Both,
    Or,
    Xor,
    And,
    /// `==`
    Equal,
    /// `<`
    Compare,
    /// `.`, `|>`
    Concat,
    Shift,
    Plus,
    Times,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    Comment,
    /// What is no PHP.
    Markup,
    /// `<?php` or `<?`
    Tag,
    /// `<?=`
    Echo,
    /// `?>`
    Leave,
    /// `a`, `\A\b`
    Word,
    /// `$a`
    Variable,
    Number,
    /// `(int)`
    Cast,
    /// A string without code in it.
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a`, `$a[0]` and `$a->b` in a string.
    Reference,
    /// The `{` of `{$a}`, and `${`.
    Code,
    CodeEnd,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

const OPERATORS: &[&[u8]] = &[
    b"?->", b"...", b"<=>", b"===", b"!==", b"**=", b"??=", b"<<=", b">>=", b"->", b"=>", b"::", b"??", b"**", b"==", b"!=", b"<>",
    b"<=", b">=", b"&&", b"||", b"|>", b"++", b"--", b"+=", b"-=", b"*=", b"/=", b".=", b"%=", b"&=", b"|=", b"^=", b"<<", b">>", b"#[",
];

const CASTS: &[&[u8]] = &[
    b"int", b"integer", b"bool", b"boolean", b"float", b"double", b"real", b"string", b"binary", b"array", b"object", b"unset", b"void",
];

/// The level of an operator, or of a word that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"??" | b"?" => Level::Null,
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"|" => Level::Or,
        b"^" => Level::Xor,
        b"&" => Level::And,
        b"==" | b"!=" | b"<>" | b"===" | b"!==" | b"<=>" => Level::Equal,
        b"<" | b">" | b"<=" | b">=" => Level::Compare,
        b"." | b"|>" => Level::Concat,
        b"<<" | b">>" => Level::Shift,
        b"+" | b"-" => Level::Plus,
        b"*" | b"/" | b"%" | b"**" => Level::Times,
        _ => return None,
    })
}

/// What closes the string being read: a quote, or the label of a heredoc.
#[derive(Clone, Copy)]
enum Quote {
    Mark(u8),
    Label(usize, usize),
}

enum State {
    Markup,
    Text(Quote),
    /// The code in a string or, at the bottom, that of the file, and the braces
    /// open in it.
    Code(u32),
}

/// What ends a piece of a string.
enum Stop {
    /// What closes it is this long.
    Close(usize),
    Code,
    Reference,
    Never,
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn starts_name(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_name(byte) || byte.is_ascii_digit()
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src.get(start..).map_or(src.len(), |rest| rest.iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length))
}

fn find(src: &[u8], start: usize, text: &[u8]) -> Option<usize> {
    src.get(start..)?.windows(text.len()).position(|part| part == text).map(|length| start + length)
}

impl Quote {
    /// The end of the closer at `end`, if it stands there.
    fn closes(self, src: &[u8], end: usize) -> Option<usize> {
        match self {
            Quote::Mark(mark) => (at(src, end) == mark).then_some(end + 1),
            Quote::Label(from, to) => {
                let label = &src[from..to];
                let start = past(src, end, |byte| matches!(byte, b' ' | b'\t'));
                let line = end == 0 || src[end - 1] == b'\n';
                (line && src[start..].starts_with(label) && !in_word(at(src, start + label.len()))).then_some(start + label.len())
            }
        }
    }

    /// Where the piece of the string that starts at `start` ends.
    fn piece(self, src: &[u8], start: usize) -> (usize, Stop) {
        let mut end = start;
        while end < src.len() {
            if let Some(after) = self.closes(src, end) {
                return (end, Stop::Close(after - end));
            }
            match (src[end], at(src, end + 1)) {
                (b'\\', b'\n' | b'\r') => end += 1,
                (b'\\', _) => end += 2,
                (b'{', b'$') | (b'$', b'{') => return (end, Stop::Code),
                (b'$', second) if starts_name(second) => return (end, Stop::Reference),
                _ => end += 1,
            }
        }
        (src.len(), Stop::Never)
    }

    /// The quote at `start` and where the text after it begins. The code in a
    /// nowdoc is only text, so it has none.
    fn at(src: &[u8], start: usize) -> Option<(Quote, usize)> {
        let from = start + usize::from(matches!(at(src, start), b'b' | b'B'));
        match at(src, from) {
            b'"' => Some((Quote::Mark(b'"'), from + 1)),
            b'`' if from == start => Some((Quote::Mark(b'`'), from + 1)),
            b'<' => heredoc(src, from).filter(|(_, _, raw)| !raw).map(|(quote, after, _)| (quote, after)),
            _ => None,
        }
    }
}

/// The label of the heredoc at `start`, where its text begins and whether that
/// is a nowdoc: `<<<A`, `<<<"A"`, `<<<'A'`.
fn heredoc(src: &[u8], start: usize) -> Option<(Quote, usize, bool)> {
    if !src[start..].starts_with(b"<<<") {
        return None;
    }
    let open = past(src, start + 3, |byte| matches!(byte, b' ' | b'\t'));
    let mark = at(src, open);
    let quoted = matches!(mark, b'"' | b'\'');
    let from = open + usize::from(quoted);
    let to = past(src, from, in_word);
    let after = to + usize::from(quoted);
    let ends = matches!((at(src, after), at(src, after + 1)), (b'\n', _) | (b'\r', b'\n'));
    let holds = starts_name(at(src, from)) && (!quoted || at(src, to) == mark) && ends;
    holds.then(|| (Quote::Label(from, to), past(src, after, |byte| byte != b'\n') + 1, mark == b'\''))
}

/// The string without code at `start`: `'a'`, or a nowdoc.
fn literal(src: &[u8], start: usize) -> Option<Raw> {
    let from = start + usize::from(matches!(at(src, start), b'b' | b'B'));
    if at(src, from) == b'\'' {
        let mut end = from + 1;
        while end < src.len() && src[end] != b'\'' {
            end += 1 + usize::from(src[end] == b'\\');
        }
        let sort = if end < src.len() { Sort::Text } else { Sort::Broken };
        return Some(Raw { sort, start, end: (end + 1).min(src.len()) });
    }
    let (quote, mut end, _) = heredoc(src, from).filter(|(.., raw)| *raw)?;
    while end < src.len() {
        if let Some(after) = quote.closes(src, end) {
            return Some(Raw { sort: Sort::Text, start, end: after });
        }
        end = past(src, end, |byte| byte != b'\n') + 1;
    }
    Some(Raw { sort: Sort::Broken, start, end: src.len() })
}

/// `$a`, `$a[0]`, `$a[b]`, `$a->b` in a string.
fn reference(src: &[u8], start: usize) -> usize {
    let end = past(src, start + 1, in_word);
    let arrow = if src[end..].starts_with(b"->") { 2 } else { 3 * usize::from(src[end..].starts_with(b"?->")) };
    if arrow > 0 && starts_name(at(src, end + arrow)) {
        return past(src, end + arrow, in_word);
    }
    if at(src, end) == b'[' {
        let close = past(src, end + 1, |byte| in_word(byte) || matches!(byte, b'$' | b'-'));
        if close > end + 1 && at(src, close) == b']' {
            return close + 1;
        }
    }
    end
}

/// `1_000.5e-3`, `0x1F`, `1.`; the dots of `1...$a` belong to no number.
fn number(src: &[u8], start: usize) -> usize {
    let based = at(src, start) == b'0' && at(src, start + 1).is_ascii_alphabetic();
    let mut dotted = at(src, start) == b'.';
    let mut end = start + usize::from(dotted);
    loop {
        end = past(src, end, |byte| byte.is_ascii_alphanumeric() || byte == b'_');
        let exponent = !based && matches!(src[end - 1], b'e' | b'E');
        match at(src, end) {
            b'+' | b'-' if exponent => end += 1,
            b'.' if !dotted && !based && !matches!(at(src, end + 1), b'.' | b'=') => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// `a`, `A\b`, `\A\b`
fn word(src: &[u8], start: usize) -> usize {
    let mut end = past(src, start + usize::from(src[start] == b'\\'), in_word);
    while at(src, end) == b'\\' && starts_name(at(src, end + 1)) {
        end = past(src, end + 1, in_word);
    }
    end
}

/// `(int)`, `( int )`
fn cast(src: &[u8], start: usize) -> Option<usize> {
    let gap = |byte: u8| matches!(byte, b' ' | b'\t');
    let from = past(src, start + 1, gap);
    let to = past(src, from, in_word);
    let close = past(src, to, gap);
    let known = CASTS.iter().any(|cast| cast.eq_ignore_ascii_case(&src[from..to]));
    (known && at(src, close) == b')').then_some(close + 1)
}

fn is_blank(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, 0x0b | 0x00)
}

/// The token of code at `start`.
fn token(src: &[u8], start: usize) -> Raw {
    let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
    // A comment ends with its line, or with the code it stands in.
    let line = || {
        let end = past(src, start, |byte| byte != b'\n');
        find(&src[..end], start, b"?>").unwrap_or(end)
    };
    match (src[start], at(src, start + 1)) {
        (byte, _) if is_blank(byte) => cut(Sort::Blank, past(src, start, is_blank)),
        (b'?', b'>') => cut(Sort::Leave, start + 2),
        (b'/', b'/') => cut(Sort::Comment, line()),
        (b'/', b'*') => cut(Sort::Comment, find(src, start + 2, b"*/").map_or(src.len(), |end| end + 2)),
        (b'#', second) if second != b'[' => cut(Sort::Comment, line()),
        (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => cut(Sort::Number, number(src, start)),
        (b'$', second) if starts_name(second) => cut(Sort::Variable, past(src, start + 1, in_word)),
        (byte, second) if starts_name(byte) || byte == b'\\' && starts_name(second) => cut(Sort::Word, word(src, start)),
        (b'(', _) if cast(src, start).is_some() => cut(Sort::Cast, cast(src, start).unwrap_or(start)),
        (byte, _) if byte.is_ascii_punctuation() && byte != b'\\' => {
            let known = OPERATORS.iter().find(|op| src[start..].starts_with(op));
            cut(Sort::Operator, start + known.map_or(1, |op| op.len()))
        }
        _ => cut(Sort::Other, start + 1),
    }
}

/// The markup at `start`, or the tag that ends it.
fn markup(src: &[u8], start: usize) -> Raw {
    let opens = |index: usize| {
        let rest = &src[index..];
        let named = rest.len() >= 5 && rest[..5].eq_ignore_ascii_case(b"<?php") && rest.get(5).is_none_or(|byte| is_blank(*byte));
        // `<? $a`: the short tag, which `<?xml` is not.
        let short = rest.starts_with(b"<?") && rest.get(2).is_none_or(|byte| is_blank(*byte) || matches!(byte, b'$' | b'/' | b'#'));
        if rest.starts_with(b"<?=") { Some((Sort::Echo, 3)) } else { named.then_some((Sort::Tag, 5)).or(short.then_some((Sort::Tag, 2))) }
    };
    if let Some((sort, length)) = opens(start) {
        return Raw { sort, start, end: start + length };
    }
    let end = (start..src.len()).find(|index| src[*index] == b'<' && opens(*index).is_some()).unwrap_or(src.len());
    let sort = if src[start..end].iter().all(|byte| is_blank(*byte)) { Sort::Blank } else { Sort::Markup };
    Raw { sort, start, end }
}

/// The next token of a string, or none if it never closes.
fn text(src: &[u8], start: usize, quote: Quote, states: &mut Vec<State>) -> Option<Raw> {
    let (end, stop) = quote.piece(src, start);
    let (sort, end) = match stop {
        _ if end > start => (Sort::Piece, end),
        Stop::Close(length) => {
            states.pop();
            (Sort::Unquote, end + length)
        }
        Stop::Code => {
            states.push(State::Code(0));
            (Sort::Code, start + if src[start] == b'$' { 2 } else { 1 })
        }
        Stop::Reference => (Sort::Reference, reference(src, start)),
        Stop::Never => {
            states.pop();
            return None;
        }
    };
    Some(Raw { sort, start, end })
}

/// The next token of code, and what it leads into.
fn code(src: &[u8], start: usize, states: &mut Vec<State>) -> Raw {
    if let Some(literal) = literal(src, start) {
        return literal;
    }
    if let Some((quote, after)) = Quote::at(src, start) {
        let (end, stop) = quote.piece(src, after);
        return match stop {
            Stop::Close(length) => Raw { sort: Sort::Text, start, end: end + length },
            Stop::Never => Raw { sort: Sort::Broken, start, end: past(src, after, |byte| byte != b'\n') },
            _ => {
                states.push(State::Text(quote));
                Raw { sort: Sort::Quote, start, end: after }
            }
        };
    }
    let mut next = token(src, start);
    let inner = states.len() > 1;
    match (states.last_mut(), next.sort, src[start]) {
        (Some(State::Code(depth)), Sort::Operator, b'{') => *depth += 1,
        (Some(State::Code(depth)), Sort::Operator, b'}') if *depth > 0 => *depth -= 1,
        (_, Sort::Operator, b'}') if inner => {
            states.pop();
            next.sort = Sort::CodeEnd;
        }
        (_, Sort::Leave, _) => {
            states.clear();
            states.push(State::Markup);
        }
        _ => {}
    }
    next
}

/// All tokens of `src`, one after the other and without gaps.
pub fn scan(src: &[u8]) -> Vec<Raw> {
    let (mut found, mut states, mut start): (Vec<Raw>, _, _) = (Vec::new(), vec![State::Markup], 0);
    // What stands after `__halt_compiler();` is data.
    let mut halts = false;
    while start < src.len() {
        let next = match states.last() {
            Some(State::Text(quote)) => {
                let quote = *quote;
                let Some(next) = text(src, start, quote, &mut states) else { continue };
                next
            }
            Some(State::Code(_)) => code(src, start, &mut states),
            _ => {
                let next = markup(src, start);
                if matches!(next.sort, Sort::Tag | Sort::Echo) {
                    states = vec![State::Code(0)];
                }
                next
            }
        };
        start = next.end;
        found.push(next);
        halts |= next.sort == Sort::Word && src[next.start..next.end].eq_ignore_ascii_case(b"__halt_compiler");
        if halts && start < src.len() && (next.sort == Sort::Leave || src[next.start..next.end] == *b";") {
            found.push(Raw { sort: Sort::Markup, start, end: src.len() });
            break;
        }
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
            Sort::Code | Sort::CodeEnd => b'$',
            // `#[`
            Sort::Operator => src[token.end - 1],
            _ => continue,
        };
        let opener = match (token.sort, kind) {
            (Sort::Quote | Sort::Code, _) | (Sort::Operator, b'(' | b'[' | b'{') => {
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
            _ if matches!(opener, b'{' | b'$' | b'"') => open.iter().rposition(|(_, kind)| *kind == opener),
            _ => None,
        };
        if let Some(found) = found {
            (mates[index], mates[open[found].0]) = (open[found].0, index);
            open.truncate(found);
        }
    }
    mates
}
