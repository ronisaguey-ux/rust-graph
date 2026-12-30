//! Where the words, numbers, operators, strings, patterns and comments of Awk
//! end, and which brackets belong together.
//!
//! A `/` divides after a value and begins a pattern anywhere else, so the
//! scanner remembers what stood before.

/// What an operator between two values does, from the loosest to the tightest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Either,
    Both,
    /// `(a, b) in c`
    In,
    /// `~`, `!~`
    Match,
    Compare,
    Plus,
    Times,
    /// `^`, `**`
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    /// Also a line end after a `\`.
    Blank,
    Comment,
    /// A line end.
    Line,
    /// Also `a::b`.
    Word,
    Number,
    Text,
    /// `/a/`, `@/a/`
    Pattern,
    /// Text or a pattern that never closes.
    Broken,
    /// `@include "a"`, `@load "a"`, `@namespace "a"`
    Directive,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// Length of the operator starting at `start`, if one stands there.
#[inline]
fn operator_len(src: &[u8], start: usize, byte: u8, second: u8) -> usize {
    match (byte, second) {
        (b'*', b'*') => if at(src, start + 2) == b'=' { 3 } else { 2 },
        (b'^' | b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%', b'=')
        | (b'|', b'&' | b'|')
        | (b'&', b'&')
        | (b'>', b'>')
        | (b'!', b'~')
        | (b'+', b'+')
        | (b'-', b'-') => 2,
        (b'(' | b')' | b'{' | b'}' | b'[' | b']' | b',' | b';' | b'=' | b'!' | b'<' | b'>' | b'~' | b'+' | b'-' | b'*' | b'/' | b'%' | b'^' | b'|' | b'?' | b':' | b'$' | b'&', _) => 1,
        _ => 0,
    }
}

/// The level of an operator that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"in" => Level::In,
        b"~" | b"!~" => Level::Match,
        b"<" | b">" | b"<=" | b">=" | b"==" | b"!=" => Level::Compare,
        b"+" | b"-" => Level::Plus,
        b"*" | b"/" | b"%" => Level::Times,
        b"^" | b"**" => Level::Power,
        _ => return None,
    })
}

/// The words that are no names wherever they stand.
pub fn is_reserved(word: &[u8]) -> bool {
    matches!(
        word,
        b"BEGIN" | b"END" | b"function" | b"func" | b"if" | b"else" | b"while" | b"for" | b"do" | b"break" | b"continue" | b"next"
            | b"nextfile" | b"exit" | b"return" | b"delete" | b"in" | b"print" | b"printf" | b"getline"
    )
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c | 0x00)
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

/// The end of the line end at `start`, if one stands there.
fn line_end(src: &[u8], start: usize) -> Option<usize> {
    match (at(src, start), at(src, start + 1)) {
        (b'\n', _) => Some(start + 1),
        (b'\r', b'\n') => Some(start + 2),
        _ => None,
    }
}

/// The index after the `\` at `start` and what it stands before.
fn escaped(src: &[u8], start: usize) -> usize {
    line_end(src, start + 1).unwrap_or(start + 2)
}

/// The end of the string whose quote is at `start`. It ends in its line, unless
/// a `\` stands before the line does.
fn quoted(src: &[u8], start: usize) -> Option<usize> {
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' => end = escaped(src, end),
            b'\n' => return None,
            b'"' => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// The end of the pattern whose `/` is at `start`. One in brackets, `[/]`, does
/// not close it, but where that leaves it open the first one does.
fn pattern(src: &[u8], start: usize) -> Option<usize> {
    let (mut end, mut first, mut class) = (start + 1, None, None);
    while end < src.len() {
        match (src[end], class) {
            (b'\\', _) => end = escaped(src, end),
            (b'\n', _) => return first,
            (b'/', None) => return Some(end + 1),
            (b'[', None) => {
                // A `]` that stands first is one of those meant.
                end += 1 + usize::from(at(src, end + 1) == b'^');
                class = Some(end);
            }
            (b']', Some(from)) if end > from => (end, class) = (end + 1, None),
            (b'[', Some(_)) if matches!(at(src, end + 1), b':' | b'.' | b'=') => {
                let close = [at(src, end + 1), b']'];
                let line = past(src, end + 2, |byte| byte != b'\n');
                let found = src[end + 2..line].windows(2).position(|pair| pair == close);
                end = found.map_or(end + 1, |found| end + found + 4);
            }
            (byte, _) => {
                end += 1;
                first = first.or((byte == b'/').then_some(end));
            }
        }
    }
    first
}

/// `1.5e-3`, `.5`, `0x1.fp+3`
fn number_end(src: &[u8], start: usize) -> usize {
    let hexadecimal = at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X') && at(src, start + 2).is_ascii_hexdigit();
    let digits = |from: usize| past(src, from, |byte| if hexadecimal { byte.is_ascii_hexdigit() } else { byte.is_ascii_digit() });
    let mut end = digits(if hexadecimal { start + 2 } else { start });
    if at(src, end) == b'.' {
        end = digits(end + 1);
    }
    let raised = if hexadecimal { matches!(at(src, end), b'p' | b'P') } else { matches!(at(src, end), b'e' | b'E') };
    let sign = usize::from(matches!(at(src, end + 1), b'+' | b'-'));
    if raised && at(src, end + 1 + sign).is_ascii_digit() {
        return past(src, end + 1 + sign, |byte| byte.is_ascii_digit());
    }
    end
}

/// The end of `@include "a"`, or of the word where no text follows it.
fn directive_end(src: &[u8], start: usize) -> Option<usize> {
    let end = past(src, start + 1, in_word);
    if !matches!(&src[start + 1..end], b"include" | b"load" | b"namespace") {
        return None;
    }
    let text = past(src, end, is_blank);
    if at(src, text) == b'"' { quoted(src, text) } else { None }
}

/// What stood before the token that is read next.
#[derive(Default)]
struct Before {
    /// It ends a value, so a `/` divides.
    value: bool,
    /// It is a value that follows another, so it is not assigned to.
    joined: bool,
    /// It is the word of a statement that tests what is in the next bracket.
    tests: bool,
    /// Whether each open `(` holds what a statement tests.
    heads: Vec<bool>,
}

impl Before {
    fn next(&mut self, src: &[u8], token: Raw) {
        let text = &src[token.start..token.end];
        let tests = token.sort == Sort::Word && matches!(text, b"if" | b"while" | b"for" | b"switch");
        let value = match token.sort {
            Sort::Blank | Sort::Comment => return,
            Sort::Word => !is_reserved(text) && !tests && text != b"case",
            Sort::Number | Sort::Text | Sort::Pattern | Sort::Broken => true,
            Sort::Operator => match text {
                b"(" => {
                    self.heads.push(self.tests);
                    false
                }
                b")" => !self.heads.pop().unwrap_or(false),
                b"]" => true,
                b"++" | b"--" => self.value,
                _ => false,
            },
            _ => false,
        };
        self.joined = value && self.value && token.sort != Sort::Operator;
        (self.value, self.tests) = (value, tests);
    }

    /// The token at `start`.
    fn token(&self, src: &[u8], start: usize) -> Raw {
        let cut = |sort: Sort, end: usize| Raw { sort, start, end: end.clamp(start + 1, src.len()) };
        let line = || past(src, start, |byte| byte != b'\n');
        let closed = |sort: Sort, end: Option<usize>| end.map_or_else(|| cut(Sort::Broken, line()), |end| cut(sort, end));
        if start == 0 && src.starts_with(b"\xef\xbb\xbf") {
            return cut(Sort::Blank, 3);
        }
        if let Some(end) = line_end(src, start) {
            return cut(Sort::Line, end);
        }
        match (src[start], at(src, start + 1)) {
            (b'\\', _) if line_end(src, start + 1).is_some() => cut(Sort::Blank, escaped(src, start)),
            (byte, _) if is_blank(byte) => cut(Sort::Blank, past(src, start + 1, |b| is_blank(b) && b != b'\r')),
            (b'#', _) => cut(Sort::Comment, line()),
            (b'"', _) => closed(Sort::Text, quoted(src, start)),
            (b'@', b'/') => closed(Sort::Pattern, pattern(src, start + 1)),
            (b'@', _) => directive_end(src, start).map_or_else(|| cut(Sort::Operator, start + 1), |end| cut(Sort::Directive, end)),
            (b'/', _) if !self.value => closed(Sort::Pattern, pattern(src, start)),
            // `a b /= c/`
            (b'/', b'=') if self.joined => match pattern(src, start) {
                Some(end) => cut(Sort::Pattern, end),
                None => cut(Sort::Operator, start + 2),
            },
            (byte, second) if byte.is_ascii_digit() || byte == b'.' && second.is_ascii_digit() => cut(Sort::Number, number_end(src, start)),
            (byte, _) if starts_word(byte) => {
                let end = past(src, start, in_word);
                let named = src[end..].starts_with(b"::") && starts_word(at(src, end + 2));
                cut(Sort::Word, if named { past(src, end + 2, in_word) } else { end })
            }
            (byte, second) => match operator_len(src, start, byte, second) {
                0 => cut(Sort::Other, start + 1),
                len => cut(Sort::Operator, start + len),
            },
        }
    }
}

/// All tokens of `src`, one after the other and without gaps.
pub fn scan(src: &[u8]) -> Vec<Raw> {
    let (mut found, mut before, mut start) = (Vec::with_capacity(src.len() / 4), Before::default(), 0);
    while start < src.len() {
        let token = before.token(src, start);
        before.next(src, token);
        start = token.end;
        found.push(token);
    }
    found
}

/// The index of the closer of each opener and the other way round. A bracket
/// that has none is its own.
pub fn pairs(src: &[u8], code: &[Raw]) -> Vec<usize> {
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let mut open: Vec<usize> = Vec::with_capacity(16);
    for (index, token) in code.iter().enumerate().filter(|(_, token)| token.sort == Sort::Operator) {
        let opener = match src[token.start] {
            byte @ (b'(' | b'[' | b'{') => {
                // No statements stand in a value, so what is open has no end.
                while byte == b'{' && open.last().is_some_and(|last| src[code[*last].start] != b'{') {
                    open.pop();
                }
                open.push(index);
                continue;
            }
            b')' => b'(',
            b']' => b'[',
            b'}' => b'{',
            _ => continue,
        };
        // A brace closes what was left open in it; another closer only its own.
        let found = open.iter().rposition(|index| src[code[*index].start] == opener);
        if let Some(found) = found.filter(|found| opener == b'{' || found + 1 == open.len()) {
            (mates[index], mates[open[found]]) = (open[found], index);
            open.truncate(found);
        }
    }
    mates
}

#[cfg(test)]
mod tests {
    use super::{pairs, scan, Sort};

    /// The tokens of `src` that are not blank, with a `!` after broken ones.
    fn cut(src: &str) -> String {
        let shown = scan(src.as_bytes()).into_iter().filter(|token| token.sort != Sort::Blank).map(|token| {
            let mark = if matches!(token.sort, Sort::Broken | Sort::Other) { "!" } else { "" };
            format!("{}{mark}", &src[token.start..token.end])
        });
        shown.collect::<Vec<String>>().join(" ~ ")
    }

    #[test]
    fn a_slash_divides_after_a_value() {
        assert_eq!(cut("a / b / c"), "a ~ / ~ b ~ / ~ c");
        assert_eq!(cut("a[1] / b(c) / $2 / 3"), "a ~ [ ~ 1 ~ ] ~ / ~ b ~ ( ~ c ~ ) ~ / ~ $ ~ 2 ~ / ~ 3");
        assert_eq!(cut("a ~ / b / || !/c/"), "a ~ ~ ~ / b / ~ || ~ ! ~ /c/");
        assert_eq!(cut("if (a) /b/; (a) /b/"), "if ~ ( ~ a ~ ) ~ /b/ ~ ; ~ ( ~ a ~ ) ~ / ~ b ~ /");
        assert_eq!(cut("a++ / 2"), "a ~ ++ ~ / ~ 2");
    }

    #[test]
    fn a_pattern_may_begin_with_an_equals_sign() {
        assert_eq!(cut("print $/= b/ c /= d/ }"), "print ~ $ ~ /= b/ ~ c ~ /= d/ ~ }");
        assert_eq!(cut("a /= b / c"), "a ~ /= ~ b ~ / ~ c");
        assert_eq!(cut("if (a) b /= c /d"), "if ~ ( ~ a ~ ) ~ b ~ /= ~ c ~ / ~ d");
    }

    #[test]
    fn a_slash_in_brackets_closes_no_pattern() {
        assert_eq!(cut("~ /[]/]a/, /[[:alpha:]/]/, /[/"), "~ ~ /[]/]a/ ~ , ~ /[[:alpha:]/]/ ~ , ~ /[/");
        assert_eq!(cut("/a\nb"), "/a! ~ \n ~ b");
    }

    #[test]
    fn numbers_and_qualified_names_are_one_token() {
        assert_eq!(cut("0x1.fp+3 1.5e-3 .5 1e 0x a::b c:: d"), "0x1.fp+3 ~ 1.5e-3 ~ .5 ~ 1 ~ e ~ 0 ~ x ~ a::b ~ c ~ : ~ : ~ d");
    }

    #[test]
    fn a_line_goes_on_after_a_backslash() {
        assert_eq!(cut("a \\\nb \\\r\nc\r\n\"d\\\ne\" \"f\ng"), "a ~ b ~ c ~ \r\n ~ \"d\\\ne\" ~ \"f! ~ \n ~ g");
    }

    #[test]
    fn a_directive_has_its_text() {
        assert_eq!(cut("@include \"a\" @f(b) @load c @/d/"), "@include \"a\" ~ @ ~ f ~ ( ~ b ~ ) ~ @ ~ load ~ c ~ @/d/");
    }

    #[test]
    fn a_brace_ends_the_brackets_before_it() {
        let src = b"if (a { b[1) }";
        let code: Vec<_> = scan(src).into_iter().filter(|token| token.sort != Sort::Blank).collect();
        assert_eq!(pairs(src, &code), [0, 1, 2, 8, 4, 5, 6, 7, 3]);
    }

    #[test]
    fn blanks_coalesce_without_swallowing_crlf() {
        let src = b"a   \t  b \r\nc\t\t\n";
        let tokens = scan(src);
        assert_eq!(tokens.first().map(|t| t.start), Some(0));
        assert_eq!(tokens.last().map(|t| t.end), Some(src.len()));
        assert!(tokens.windows(2).all(|p| p[0].end == p[1].start));
        // Consecutive horizontal blanks merge into a single Blank token, and `\r\n` stays Line.
        let kinds: Vec<(Sort, &[u8])> = tokens.iter().map(|t| (t.sort, &src[t.start..t.end])).collect();
        assert_eq!(
            kinds,
            vec![
                (Sort::Word, &b"a"[..]),
                (Sort::Blank, &b"   \t  "[..]),
                (Sort::Word, &b"b"[..]),
                (Sort::Blank, &b" "[..]),
                (Sort::Line, &b"\r\n"[..]),
                (Sort::Word, &b"c"[..]),
                (Sort::Blank, &b"\t\t"[..]),
                (Sort::Line, &b"\n"[..]),
            ]
        );
    }

    #[test]
    fn multi_byte_operators_scan_whole() {
        assert_eq!(
            cut("a **= b ** c ^= d |& e || f && g == h != i <= j >= k >> l !~ m ++ -- += -= *= n /= o %= p"),
            "a ~ **= ~ b ~ ** ~ c ~ ^= ~ d ~ |& ~ e ~ || ~ f ~ && ~ g ~ == ~ h ~ != ~ i ~ <= ~ j ~ >= ~ k ~ >> ~ l ~ !~ ~ m ~ ++ ~ -- ~ += ~ -= ~ *= ~ n ~ /= ~ o ~ %= ~ p"
        );
    }
}
