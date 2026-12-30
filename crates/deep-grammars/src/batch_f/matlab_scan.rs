//! Where the words, numbers, operators, strings and comments of MATLAB and
//! Octave end, and which brackets belong together. Std only.
//!
//! None of this can be told from the bytes at one place. `'` closes a value or
//! opens a text, a blank separates two elements in `[a -b]` and nothing in
//! `(a -b)`, a line break ends a statement, a row or nothing, and `hold on` is a
//! call whose argument is the rest of the line. So the file is cut in one pass
//! that knows the brackets around it and whether a value stands before it.

/// What an operator between two values does, from the loosest to the tightest:
/// the precedence of the Octave manual. `^` holds tighter than what stands
/// before a value, all others hold looser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Either,
    Both,
    Or,
    And,
    Compare,
    Range,
    Plus,
    Times,
    Power,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Blank,
    /// Also the rest of a line that goes on in the next one.
    Comment,
    /// The end of a statement, or of a row of a matrix.
    Newline,
    /// The blank between two elements of a matrix.
    Space,
    Word,
    /// A reserved word where it is one.
    Keyword,
    /// The `end` of `a(end)`.
    Last,
    Number,
    Text,
    /// Text that never closes.
    Broken,
    /// What follows the name in `hold on`.
    Argument,
    Operator,
    Other,
}

#[derive(Clone, Copy, Debug)]
pub struct Raw {
    pub sort: Sort,
    pub start: usize,
    pub end: usize,
}

/// A file cut into tokens.
pub struct Scan {
    /// The tokens that mean something.
    pub code: Vec<Raw>,
    /// The blanks and the comments.
    pub gaps: Vec<Raw>,
    /// The index of the bracket that each bracket in `code` belongs to. What
    /// belongs to nothing is its own.
    pub mates: Vec<usize>,
}

/// Length in bytes of the operator starting at `start` (1, 2, or 3).
fn operator_len(src: &[u8], start: usize) -> usize {
    match (src[start], at(src, start + 1), at(src, start + 2)) {
        (b'.', b'*', b'*' | b'=') | (b'.', b'/' | b'\\' | b'^', b'=') => 3,
        (b'.', b'*' | b'/' | b'\\' | b'^' | b'\'', _)
        | (b'=' | b'~' | b'!' | b'<' | b'>' | b'/' | b'\\' | b'^', b'=', _)
        | (b'&', b'&' | b'=', _)
        | (b'|', b'|' | b'=', _)
        | (b'+', b'+' | b'=', _)
        | (b'-', b'-' | b'=', _)
        | (b'*', b'*' | b'=', _) => 2,
        _ => 1,
    }
}

/// The level of an operator that stands between two values.
pub fn level(op: &[u8]) -> Option<Level> {
    Some(match op {
        b"||" => Level::Either,
        b"&&" => Level::Both,
        b"|" => Level::Or,
        b"&" => Level::And,
        b"==" | b"~=" | b"!=" | b"<" | b">" | b"<=" | b">=" => Level::Compare,
        b":" => Level::Range,
        b"+" | b"-" | b"++" | b"--" => Level::Plus,
        b"*" | b"/" | b"\\" | b".*" | b"./" | b".\\" => Level::Times,
        b"^" | b".^" | b"**" | b".**" => Level::Power,
        _ => return None,
    })
}

/// The words that are no names, except after a dot.
pub fn is_reserved(word: &[u8]) -> bool {
    matches!(
        word,
        b"break" | b"case" | b"catch" | b"classdef" | b"continue" | b"do" | b"else" | b"elseif" | b"for" | b"function" | b"global" | b"if"
            | b"otherwise" | b"parfor" | b"persistent" | b"return" | b"spmd" | b"switch" | b"try" | b"until" | b"unwind_protect"
            | b"unwind_protect_cleanup" | b"while"
    ) || is_end(word)
}

/// `end`, `endif`, `end_try_catch`
pub fn is_end(word: &[u8]) -> bool {
    matches!(
        word,
        b"end" | b"end_try_catch" | b"end_unwind_protect" | b"endarguments" | b"endclassdef" | b"endenumeration" | b"endevents" | b"endfor"
            | b"endfunction" | b"endif" | b"endmethods" | b"endparfor" | b"endproperties" | b"endspmd" | b"endswitch" | b"endwhile"
    )
}

fn at(src: &[u8], index: usize) -> u8 {
    src.get(index).copied().unwrap_or(0)
}

/// Blank without ending the line.
fn is_blank(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c | 0x00)
}

fn starts_word(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte >= 0x80
}

fn in_word(byte: u8) -> bool {
    starts_word(byte) || byte.is_ascii_digit()
}

fn past(src: &[u8], start: usize, holds: impl Fn(u8) -> bool) -> usize {
    let start = start.min(src.len());
    src[start..].iter().position(|byte| !holds(*byte)).map_or(src.len(), |length| start + length)
}

fn line_end(src: &[u8], start: usize) -> usize {
    past(src, start, |byte| byte != b'\n')
}

/// The end of the text whose quote is at `start`, if it closes in its line. A
/// quote written twice is part of it. With `escapes` a `\` hides what follows.
fn closing(src: &[u8], start: usize, escapes: bool) -> Option<usize> {
    let quote = at(src, start);
    let mut end = start + 1;
    while end < src.len() {
        match src[end] {
            b'\\' if escapes && src[end..].starts_with(b"\\\r\n") => end += 3,
            b'\\' if escapes => end += 2,
            b'\n' => return None,
            byte if byte == quote && at(src, end + 1) == quote => end += 2,
            byte if byte == quote => return Some(end + 1),
            _ => end += 1,
        }
    }
    None
}

/// Octave reads `"\""` as one quote and MATLAB reads `"\"` as one `\`.
fn quoted(src: &[u8], start: usize) -> Option<usize> {
    let escaped = (at(src, start) == b'"').then(|| closing(src, start, true)).flatten();
    escaped.or_else(|| closing(src, start, false))
}

/// `3.5e-3`, `.5`, `0x1F`, `2i`. The dot of `1./a` and of `1...` belongs to no
/// number.
fn number_end(src: &[u8], start: usize) -> usize {
    let mut end = start;
    if at(src, start) == b'0' && matches!(at(src, start + 1), b'x' | b'X' | b'b' | b'B') {
        return past(src, start, in_word);
    }
    let mut dotted = false;
    loop {
        end = past(src, end, in_word);
        match at(src, end) {
            b'-' | b'+' if end > start && matches!(src[end - 1], b'e' | b'E' | b'd' | b'D') && at(src, end + 1).is_ascii_digit() => end += 1,
            b'.' if !dotted && !matches!(at(src, end + 1), b'*' | b'/' | b'\\' | b'^' | b'\'' | b'.') => (dotted, end) = (true, end + 1),
            _ => return end,
        }
    }
}

/// The end of the comment at `start`. `%{` and `%}` alone on their lines hold a
/// comment of many lines, which may hold others.
fn comment_end(src: &[u8], start: usize) -> usize {
    let mut end = line_end(src, start);
    if at(src, start + 1) != b'{' {
        return end;
    }
    // What stands alone on the line around `at`: `{` or `}` after the mark.
    let mark = |line: usize| {
        let first = past(src, line, is_blank);
        let alone = matches!(at(src, first), b'%' | b'#') && past(src, first + 2, is_blank) == line_end(src, first);
        if alone { at(src, first + 1) } else { 0 }
    };
    let line = src[..start].iter().rposition(|byte| *byte == b'\n').map_or(0, |newline| newline + 1);
    if mark(line) != b'{' || past(src, line, is_blank) != start {
        return end;
    }
    let mut depth = 1;
    while depth > 0 && end < src.len() {
        match mark(end + 1) {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            _ => {}
        }
        end = line_end(src, end + 1);
    }
    end
}

/// What stands in a bracket.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Holds {
    /// `[a b]`, `{a b}`
    Elements,
    /// `@(a, b)`
    Parameters,
    /// `(a, b)`, `x{a, b}`
    Values,
}

struct Scanner<'a> {
    src: &'a [u8],
    at: usize,
    found: Scan,
    /// The brackets that are open.
    open: Vec<(usize, Holds)>,
    /// A value stands before what comes next.
    value: bool,
    /// The lines declare fields: `name size type = value`.
    fields: bool,
    /// `classdef` or `function` has already been seen in `code`.
    has_classdef: bool,
    has_function: bool,
}

/// Cuts all of `src`.
pub fn scan(src: &[u8]) -> Scan {
    let cap = src.len() / 4;
    let found = Scan { code: Vec::with_capacity(cap), gaps: Vec::with_capacity(cap), mates: Vec::with_capacity(cap) };
    let mut scanner = Scanner {
        src,
        at: 0,
        found,
        open: Vec::new(),
        value: false,
        fields: false,
        has_classdef: false,
        has_function: false,
    };
    if src.starts_with(b"\xef\xbb\xbf") {
        scanner.gap(Sort::Blank, 3);
    }
    while scanner.at < src.len() {
        scanner.next();
    }
    scanner.found
}

impl<'a> Scanner<'a> {
    fn gap(&mut self, sort: Sort, end: usize) {
        self.found.gaps.push(Raw { sort, start: self.at, end });
        self.at = end;
    }

    fn push(&mut self, sort: Sort, end: usize) {
        self.found.mates.push(self.found.code.len());
        self.found.code.push(Raw { sort, start: self.at, end });
        self.at = end;
    }

    /// The text of the token that is `back` before the next one.
    fn before(&self, back: usize) -> &'a [u8] {
        let index = self.found.code.len().checked_sub(back);
        index.map_or(b"", |index| self.text(index))
    }

    fn text(&self, index: usize) -> &'a [u8] {
        self.found.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn last(&self) -> Option<Sort> {
        self.found.code.last().map(|token| token.sort)
    }

    /// The innermost bracket holds elements.
    fn is_matrix(&self) -> bool {
        self.open.last().is_some_and(|(_, holds)| *holds == Holds::Elements)
    }

    fn next(&mut self) {
        let (src, start) = (self.src, self.at);
        match (src[start], at(src, start + 1)) {
            (b'\n', _) if self.open.is_empty() || self.value && self.is_matrix() => {
                self.push(Sort::Newline, past(src, start, |byte| is_blank(byte) || byte == b'\n'));
                self.value = false;
            }
            (b'\n', _) => self.gap(Sort::Blank, start + 1),
            (byte, _) if is_blank(byte) => self.gap(Sort::Blank, past(src, start, is_blank)),
            (b'%' | b'#', _) => self.gap(Sort::Comment, comment_end(src, start)),
            (b'.', b'.') if at(src, start + 2) == b'.' => self.gap(Sort::Comment, (line_end(src, start) + 1).min(src.len())),
            // Old Octave goes on in the next line after a `\`.
            (b'\\', _) if matches!(at(src, past(src, start + 1, is_blank)), b'\n' | b'%' | b'#') => {
                self.gap(Sort::Comment, (line_end(src, start) + 1).min(src.len()));
            }
            _ => {
                self.separate();
                self.code();
            }
        }
    }

    /// Turns the blank before the next token into what separates two elements,
    /// if it does.
    fn separate(&mut self) {
        let apart = self.found.gaps.last().is_some_and(|gap| gap.end == self.at);
        let (byte, after) = (self.src[self.at], at(self.src, self.at + 1));
        let begins = match byte {
            b'\'' | b'"' | b'(' | b'[' | b'{' | b'@' | b'?' => true,
            b'.' => after.is_ascii_digit(),
            b'+' | b'-' => !is_blank(after) && !matches!(after, b'=' | b'\n'),
            b'!' | b'~' => after != b'=',
            _ => in_word(byte),
        };
        if !(apart && begins && self.value && self.is_matrix()) {
            return;
        }
        if let Some(Raw { start, end, .. }) = self.found.gaps.pop() {
            self.found.mates.push(self.found.code.len());
            self.found.code.push(Raw { sort: Sort::Space, start, end });
            self.value = false;
        }
    }

    fn code(&mut self) {
        let (src, start) = (self.src, self.at);
        match (src[start], at(src, start + 1)) {
            (b'\'', _) if self.value => self.push(Sort::Operator, start + 1),
            (b'\'' | b'"', _) => {
                match quoted(src, start) {
                    Some(end) => self.push(Sort::Text, end),
                    None => self.push(Sort::Broken, line_end(src, start)),
                }
                self.value = true;
            }
            (byte, after) if byte.is_ascii_digit() || byte == b'.' && after.is_ascii_digit() => {
                self.push(Sort::Number, number_end(src, start));
                self.value = true;
            }
            (byte, _) if starts_word(byte) => self.word(),
            (byte, _) if byte.is_ascii_punctuation() && !matches!(byte, b'$' | b'`') => self.operator(),
            _ => self.push(Sort::Other, start + 1),
        }
    }
}

impl Scanner<'_> {
    fn word(&mut self) {
        let (src, start) = (self.src, self.at);
        let end = past(src, start, in_word);
        let word = &src[start..end];
        if word == b"classdef" {
            self.has_classdef = true;
        } else if word == b"function" {
            self.has_function = true;
        }
        // `do` and `until` are Octave-only control words; in MATLAB they are ordinary identifiers.
        let octave_name = match word {
            b"do" => {
                !self.open.is_empty()
                    || !self.begins()
                    || self.fields
                    || matches!(at(src, past(src, end, is_blank)), b'=' | b'(' | b'{' | b'.' | b'\'')
            }
            b"until" => {
                !self.open.is_empty()
                    || !self.begins()
                    || self.fields
                    || matches!(at(src, past(src, end, is_blank)), b'=' | b'{' | b'.' | b'\'')
            }
            _ => false,
        };
        // A class may have a function `end`, which is called for `a(end)`.
        let named = octave_name || word == b"end" && (self.before(1) == b"function" || self.open.is_empty() && self.before(1) == b"=");
        if self.last() == Some(Sort::Operator) && self.before(1) == b"." || named || !is_reserved(word) {
            if self.open.is_empty() && self.begins() {
                self.declare(word, end);
                if let Some((from, to)) = self.argument(end) {
                    self.push(Sort::Word, end);
                    self.gap(Sort::Blank, from);
                    self.push(Sort::Argument, to);
                    self.value = false;
                    return;
                }
            }
            self.push(Sort::Word, end);
            self.value = true;
            return;
        }
        // No bracket holds a statement, so one that is open was never closed. An
        // `end` alone on its line is no index either.
        if !self.open.is_empty() {
            let clear = if word != b"end" {
                true
            } else {
                let line = src[..start].iter().rposition(|byte| *byte == b'\n').map_or(0, |newline| newline + 1);
                past(src, line, is_blank) == start && matches!(at(src, past(src, end, is_blank)), b'\n' | b';' | 0)
            };
            if clear {
                self.open.clear();
            }
        }
        let last = !self.open.is_empty();
        self.fields &= last || !is_end(word);
        self.push(if last { Sort::Last } else { Sort::Keyword }, end);
        self.value = last;
    }

    /// A statement begins with the next token.
    fn begins(&self) -> bool {
        let Some(last) = self.found.code.last() else { return true };
        let index = self.found.code.len() - 1;
        match (last.sort, self.text(index)) {
            (Sort::Newline, _) | (Sort::Operator, b";" | b",") => true,
            (Sort::Keyword, word) => matches!(word, b"do" | b"else" | b"otherwise" | b"try" | b"unwind_protect" | b"unwind_protect_cleanup"),
            // `if (a) hold on, end`
            (Sort::Operator, b")") => {
                let head = self.found.mates[index].checked_sub(1);
                head.is_some_and(|head| self.found.code[head].sort == Sort::Keyword && !matches!(self.text(head), b"case" | b"until"))
            }
            _ => false,
        }
    }

    /// `properties` and `arguments` alone on a line begin a list of fields.
    fn declare(&mut self, word: &[u8], end: usize) {
        let within = match word {
            b"properties" => self.has_classdef,
            b"arguments" => self.has_function,
            _ => return,
        };
        if !within {
            return;
        }
        let next = at(self.src, past(self.src, end, is_blank));
        self.fields |= matches!(next, b'\n' | b'(' | b'%' | b'#');
    }

    /// Where the argument of `hold on` stands, if a word that ends at `end` is
    /// called like this. A word, a number or a closed text after a word and a
    /// blank can be nothing else.
    fn argument(&self, end: usize) -> Option<(usize, usize)> {
        let (src, from) = (self.src, past(self.src, end, is_blank));
        let after = at(src, from + 1);
        let follows = match at(src, from) {
            byte if starts_word(byte) => !is_reserved(&src[from..past(src, from, in_word)]),
            byte if byte.is_ascii_digit() => true,
            b'\'' | b'"' => quoted(src, from).is_some(),
            b'-' => after.is_ascii_alphabetic(),
            b'~' => after == b'/',
            // `cd .`, `cd ..`, `cd ./a`, `cd ../a`, but not `a ./= b`
            b'.' => {
                let next = at(src, from + 1 + usize::from(after == b'.'));
                matches!(next, b'\n' | b';' | 0) || next == b'/' && at(src, from + 2) != b'='
            }
            _ => false,
        };
        if self.fields || from == end || !follows {
            return None;
        }
        let (mut to, mut next, mut depth) = (from, from, 0usize);
        while next < src.len() {
            // `variable x(m, n)`
            match src[next] {
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' | b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            match src[next] {
                b'\n' => break,
                b';' | b',' if depth == 0 => break,
                b'%' | b'#' if is_blank(src[next - 1]) => break,
                b'\'' | b'"' => next = quoted(src, next).unwrap_or(next + 1),
                _ => next += 1,
            }
            if !is_blank(src[next - 1]) {
                to = next;
            }
        }
        Some((from, to))
    }

    fn operator(&mut self) {
        let (src, start) = (self.src, self.at);
        let index = self.found.code.len();
        let length = operator_len(src, start);
        let follows = at(src, past(src, start + length, is_blank));
        let value = match &src[start..start + length] {
            opener @ (b"(" | b"[" | b"{") => {
                let holds = match opener {
                    b"(" if self.before(1) == b"@" => Holds::Parameters,
                    b"[" => Holds::Elements,
                    b"{" if !self.value => Holds::Elements,
                    _ => Holds::Values,
                };
                self.open.push((index, holds));
                false
            }
            closer @ (b")" | b"]" | b"}") => {
                let opener: &[u8] = match closer {
                    b")" => b"(",
                    b"]" => b"[",
                    _ => b"{",
                };
                let found = self.open.iter().rposition(|(open, _)| self.text(*open) == opener);
                self.push(Sort::Operator, start + 1);
                let Some(found) = found else { return };
                let (open, holds) = self.open[found];
                self.open.truncate(found);
                (self.found.mates[index], self.found.mates[open]) = (open, index);
                self.value = holds != Holds::Parameters;
                return;
            }
            b".'" => true,
            // `a++` alone, and `a ++ b`
            b"++" | b"--" => self.value && !(in_word(follows) || matches!(follows, b'(' | b'[' | b'{' | b'.' | b'\'' | b'"' | b'@')),
            _ => false,
        };
        self.push(Sort::Operator, start + length);
        self.value = value;
    }
}

#[cfg(test)]
mod tests {
    use super::{scan, Sort};

    /// The code of `src`: `~` marks the blank that separates, `|` a line that
    /// ends, `!` what is broken and `$` what a command is given.
    fn cut(src: &str) -> String {
        let found = scan(src.as_bytes()).code.into_iter().map(|token| {
            let text = &src[token.start..token.end];
            match token.sort {
                Sort::Space => "~".to_string(),
                Sort::Newline => "|".to_string(),
                Sort::Broken | Sort::Other => format!("{text}!"),
                Sort::Argument => format!("${text}"),
                _ => text.to_string(),
            }
        });
        found.collect::<Vec<String>>().join(" ")
    }

    #[test]
    fn the_tokens_cover_the_file() {
        let src = "a = [1 -2 % b\n 'c' d']; # e\n%{\nf\n%}\nhold on ;\ng (h, ...\n i)) \"\n";
        let found = scan(src.as_bytes());
        let mut all: Vec<(usize, usize)> = found.code.iter().chain(&found.gaps).map(|token| (token.start, token.end)).collect();
        all.sort_unstable();
        assert_eq!((all[0].0, all[all.len() - 1].1), (0, src.len()));
        assert!(all.windows(2).all(|pair| pair[0].1 == pair[1].0));
    }

    #[test]
    fn a_quote_after_a_value_transposes_it() {
        assert_eq!(cut("a' + b.' * c(1)' - [d]''"), "a ' + b .' * c ( 1 ) ' - [ d ] ' '");
        assert_eq!(cut("x = 'it''s' ; y = \"a\\\"b\" \"c\"\"d\""), "x = 'it''s' ; y = \"a\\\"b\" \"c\"\"d\"");
        assert_eq!(cut("z = \"C:\\\"; case 'a"), "z = \"C:\\\" ; case 'a!");
    }

    #[test]
    fn a_blank_separates_the_elements_of_a_matrix() {
        assert_eq!(cut("[a' b' 'c' -d - e -f']"), "[ a ' ~ b ' ~ 'c' ~ - d - e ~ - f ' ]");
        assert_eq!(cut("[a (1) b(1, c -2) ~d ~= e .5 .* 2]"), "[ a ~ ( 1 ) ~ b ( 1 , c - 2 ) ~ ~ d ~= e ~ .5 .* 2 ]");
        assert_eq!(cut("{@(x) x' 1; @sin, ...\n 'a'\n 2\n}"), "{ @ ( x ) x ' ~ 1 ; @ sin , 'a' | 2 | }");
        assert_eq!(cut("[a ...\n b]"), "[ a ~ b ]");
        assert_eq!(cut("a{b (1), {c (1)}} {d (1)}"), "a { b ( 1 ) , { c ~ ( 1 ) } } { d ( 1 ) }");
    }

    #[test]
    fn a_number_keeps_no_operator() {
        assert_eq!(cut("1./x 2.^-1e-3 0x1F 3i 4.5.*6 7...\n+8"), "1 ./ x 2 .^ - 1e-3 0x1F 3i 4.5 .* 6 7 + 8");
    }

    #[test]
    fn a_comment_may_have_many_lines() {
        assert_eq!(cut("a # b\n#{\nc\n %{\n d\n %}\ne\n#}\nf %{ g\nh"), "a | | f | h");
        assert_eq!(cut("a \\ % b\n + c \\ d"), "a + c \\ d");
    }

    #[test]
    fn a_word_after_a_word_is_the_argument_of_a_command() {
        assert_eq!(cut("hold on; warning off all % why\nclose all, axis equal"), "hold $on ; warning $off all | close $all , axis $equal");
        assert_eq!(cut("if (a) hold on, end\ndisp 'a; b'\npkg load x-y"), "if ( a ) hold $on , end | disp $'a; b' | pkg $load x-y");
        assert_eq!(cut("variable x(m, n) y; cd ..\naddpath ../a, cd ."), "variable $x(m, n) y ; cd $.. | addpath $../a , cd $.");
        assert_eq!(cut("a -1; a - b; a (1); b '; try c end; x.y z"), "a - 1 ; a - b ; a ( 1 ) ; b ' ; try c end ; x . y z");
        assert_eq!(cut("classdef A\nproperties\n b double = 1\nend\n c d"), "classdef A | properties | b double = 1 | end | c $d");
    }

    #[test]
    fn a_word_that_begins_a_statement_ends_the_brackets_before_it() {
        assert_eq!(cut("a(b(end)\nend\nx.end(1:end)"), "a ( b ( end ) end | x . end ( 1 : end )");
        let found = scan(b"a(b(1]\nif c)");
        assert!(found.mates.iter().enumerate().all(|(index, mate)| index == *mate));
    }

    #[test]
    fn do_and_until_are_names_in_expressions_and_brackets() {
        let matrix = scan(b"[dz; dn; dv; do]");
        assert_eq!(matrix.mates[0], matrix.code.len() - 1);
        assert_eq!(matrix.code[matrix.code.len() - 2].sort, Sort::Word);

        assert_eq!(cut("do = 1; until = f(do, until); x = do';"), "do = 1 ; until = f ( do , until ) ; x = do ' ;");

        let oct = scan(b"do\n a++;\nuntil (a > 3)");
        assert_eq!(oct.code[0].sort, Sort::Keyword);
        assert!(oct.code.iter().any(|t| t.sort == Sort::Keyword && &b"do\n a++;\nuntil (a > 3)"[t.start..t.end] == b"until"));
    }
}
