//! Where each Erlang token ends and what it is, for the grammar and for the
//! lexer-side reader in `src/parser/erlang.rs`, which cut with the same file.
//!
//! What a few tokens are depends on what stands around them. A `.` ends a form
//! only before a blank. A `-` that opens a form opens an attribute, whose name
//! may be a keyword (`-if`). `fun` starts clauses, a type or the name of a
//! function. `catch` stands before a value or opens the handlers of a `try`.
//! `maybe` and `else` are keywords since OTP 25, and were atoms before: they are
//! keywords where a body can follow.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Class {
    Blank,
    Comment,
    /// `-module`: what opens an attribute, with its name.
    Attribute,
    Atom,
    Variable,
    /// `?NAME`, `??NAME`
    Macro,
    /// A number or a character.
    Constant,
    Text,
    /// A string or a quoted atom that never ends.
    Broken,
    Keyword,
    /// The `catch` of a `try`.
    Handlers,
    /// `fun` before the name of a function: `fun f/1`.
    Refer,
    /// `fun` of a type: `fun((A) -> B)`.
    FunType,
    Open(Bracket),
    Close(Bracket),
    /// A bracket that the text of a macro opens and never closes.
    Unclosed,
    Comma,
    Semicolon,
    /// The `.` that ends a form.
    Stop,
    /// The `.` before a field of a record.
    Dot,
    Colon,
    Hash,
    Arrow,
    /// `||` and `&&`, between the parts of a comprehension.
    Bars,
    Infix(Level),
    /// `+` and `-`, which also stand before a value.
    Sign,
    Not,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Bracket {
    Group,
    List,
    Tuple,
    Binary,
}

/// The operators from the loosest to the tightest.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Level {
    /// `<-`, `<=`
    Generator,
    /// `=>`, `:=`
    Field,
    /// `::`
    Typed,
    /// `|`
    Union,
    /// `=`, `!`, `?=`
    Match,
    OrElse,
    AndAlso,
    Compare,
    /// `..`
    Range,
    /// `++`, `--`
    Join,
    Plus,
    Times,
}

fn operator(src: &[u8], start: usize) -> Option<(Class, usize)> {
    let pair = match (byte(src, start), byte(src, start + 1), byte(src, start + 2)) {
        (b'<', b':', b'-') | (b'<', b':', b'=') => (Class::Infix(Level::Generator), 3),
        (b'=', b':', b'=') | (b'=', b'/', b'=') => (Class::Infix(Level::Compare), 3),
        (b'.', b'.', b'.') => (Class::Constant, 3),
        (b'<', b'<', _) => (Class::Open(Bracket::Binary), 2),
        (b'>', b'>', _) => (Class::Close(Bracket::Binary), 2),
        (b'<', b'-', _) | (b'<', b'=', _) => (Class::Infix(Level::Generator), 2),
        (b'=', b'>', _) | (b':', b'=', _) => (Class::Infix(Level::Field), 2),
        (b':', b':', _) => (Class::Infix(Level::Typed), 2),
        (b'|', b'|', _) | (b'&', b'&', _) => (Class::Bars, 2),
        (b'?', b'=', _) => (Class::Infix(Level::Match), 2),
        (b'=', b'=', _) | (b'/', b'=', _) | (b'=', b'<', _) | (b'>', b'=', _) => (Class::Infix(Level::Compare), 2),
        (b'.', b'.', _) => (Class::Infix(Level::Range), 2),
        (b'+', b'+', _) | (b'-', b'-', _) => (Class::Infix(Level::Join), 2),
        (b'-', b'>', _) => (Class::Arrow, 2),
        (b'(', _, _) => (Class::Open(Bracket::Group), 1),
        (b')', _, _) => (Class::Close(Bracket::Group), 1),
        (b'[', _, _) => (Class::Open(Bracket::List), 1),
        (b']', _, _) => (Class::Close(Bracket::List), 1),
        (b'{', _, _) => (Class::Open(Bracket::Tuple), 1),
        (b'}', _, _) => (Class::Close(Bracket::Tuple), 1),
        (b',', _, _) => (Class::Comma, 1),
        (b';', _, _) => (Class::Semicolon, 1),
        (b':', _, _) => (Class::Colon, 1),
        (b'#', _, _) => (Class::Hash, 1),
        (b'|', _, _) => (Class::Infix(Level::Union), 1),
        (b'=', _, _) | (b'!', _, _) => (Class::Infix(Level::Match), 1),
        (b'<', _, _) | (b'>', _, _) => (Class::Infix(Level::Compare), 1),
        (b'+', _, _) | (b'-', _, _) => (Class::Sign, 1),
        (b'*', _, _) | (b'/', _, _) => (Class::Infix(Level::Times), 1),
        (b'.', _, _) => (Class::Dot, 1),
        _ => return None,
    };
    Some(pair)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Opened {
    Bracket,
    Maybe,
    /// A `try` whose handlers have not begun.
    Try,
    /// Any other word that waits for its `end`.
    Block,
}

/// Where a name of a record stands, which may be any word: `#if{}`, `R#r.end`.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Named {
    #[default]
    Not,
    /// The next token is the name.
    Next,
    /// The last token was one. After a `:` comes the rest: `#module:name{}`.
    Read,
}

/// Cuts one file into tokens, from its first byte on.
#[derive(Default)]
pub struct Cutter {
    /// A form has begun and has not ended.
    within: bool,
    open: Vec<Opened>,
    named: Named,
    /// The last token ends a value.
    valued: bool,
    /// The quotes that no longer end anywhere in the file.
    endless: Vec<u8>,
    /// Where the macro being defined opens what it never closes, the last first.
    unclosed: Vec<usize>,
}

impl Cutter {
    /// Resets state for a new file while keeping allocated buffer capacities.
    pub fn reset(&mut self) {
        self.within = false;
        self.open.clear();
        self.named = Named::Not;
        self.valued = false;
        self.endless.clear();
        self.unclosed.clear();
    }

    /// The class of the token at `start` and where it ends.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let first = src[start];
        if is_blank(first) {
            return (Class::Blank, run(src, start, is_blank));
        }
        if first >= 0x80 && character_at(src, start) == Some('\u{a0}') {
            return (Class::Blank, start + width(src, start));
        }
        if first == b'%' || (start == 0 && src.starts_with(b"#!")) {
            return (Class::Comment, run(src, start, |byte| byte != b'\n'));
        }
        if !self.within {
            self.open.clear();
            if let Some(end) = section_mark(src, start) {
                return (Class::Comment, end);
            }
        }
        let opens_form = !std::mem::replace(&mut self.within, true);
        if first == b'-' && opens_form {
            let name = run(src, start + 1, is_blank);
            if is_atom(src, name) {
                let end = run(src, name, is_word);
                if &src[name..end] == b"define" {
                    self.never_closed(src, end);
                }
                return (Class::Attribute, end);
            }
        }
        if self.unclosed.last() == Some(&start) {
            self.unclosed.pop();
            self.named = Named::Not;
            self.valued = false;
            let end = if is_atom(src, start) { run(src, start, is_word) } else { self.token(src, start).1 };
            return (Class::Unclosed, end);
        }
        let named = std::mem::take(&mut self.named);
        let (class, end) = match named {
            Named::Next if is_atom(src, start) => (Class::Atom, run(src, start, is_word)),
            _ => self.token(src, start),
        };
        self.named = match class {
            Class::Hash | Class::Dot => Named::Next,
            Class::Colon if named == Named::Read => Named::Next,
            Class::Atom | Class::Variable | Class::Macro if named == Named::Next => Named::Read,
            _ => Named::Not,
        };
        match class {
            Class::Open(_) => self.open.push(Opened::Bracket),
            Class::Close(_) if self.open.last() == Some(&Opened::Bracket) => drop(self.open.pop()),
            _ => {}
        }
        self.valued = match class {
            Class::Atom | Class::Variable | Class::Macro | Class::Constant | Class::Text | Class::Close(_) => true,
            _ => class == Class::Keyword && &src[start..end] == b"end",
        };
        (class, end)
    }

    /// Where the form that goes on at `at` opens brackets or blocks that are
    /// still open at its stop. A macro that no build uses is cut into tokens
    /// and never parsed.
    fn never_closed(&mut self, src: &[u8], mut at: usize) {
        let mut form = Cutter { within: true, endless: std::mem::take(&mut self.endless), ..Cutter::default() };
        let (mut open, mut blocks) = (Vec::new(), Vec::<(usize, Vec<usize>)>::new());
        let mut unclosed = std::mem::take(&mut self.unclosed);
        unclosed.clear();
        // How many of each kind are open, so that a bracket without a partner
        // is not searched for.
        let mut count = [0u32; 4];
        while form.within && at < src.len() {
            let (class, end) = form.next(src, at);
            match class {
                Class::Open(bracket) => {
                    count[bracket as usize] += 1;
                    open.push((bracket, at));
                }
                Class::Close(bracket) if count[bracket as usize] > 0 => {
                    while let Some((other, place)) = open.pop() {
                        count[other as usize] -= 1;
                        if other == bracket {
                            break;
                        }
                        unclosed.push(place);
                    }
                }
                Class::Keyword => match &src[at..end] {
                    b"case" | b"if" | b"receive" | b"try" | b"begin" | b"maybe" | b"fun" => {
                        blocks.push((at, Vec::new()));
                    }
                    b"of" | b"after" | b"else" => match blocks.last_mut() {
                        Some((_, clauses)) => clauses.push(at),
                        None => unclosed.push(at),
                    },
                    b"end" => {
                        if blocks.pop().is_none() {
                            unclosed.push(at);
                        }
                    }
                    _ => {}
                },
                Class::Handlers => match blocks.last_mut() {
                    Some((_, clauses)) => clauses.push(at),
                    None => unclosed.push(at),
                },
                _ => {}
            }
            at = end;
        }
        self.endless = form.endless;
        unclosed.extend(open.into_iter().map(|(_, place)| place));
        for (place, clauses) in blocks {
            unclosed.push(place);
            unclosed.extend(clauses);
        }
        if unclosed.len() > 1 {
            unclosed.sort_unstable_by(|one, other| other.cmp(one));
        }
        self.unclosed = unclosed;
    }

    fn token(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        match byte(src, start) {
            b'.' if is_blank(byte(src, start + 1)) || byte(src, start + 1) == b'%' => {
                self.within = false;
                (Class::Stop, start + 1)
            }
            b'0'..=b'9' => (Class::Constant, number(src, start)),
            b'$' => (Class::Constant, character(src, start + 1)),
            b'"' => self.text(src, start, Class::Text),
            b'\'' => self.text(src, start, Class::Atom),
            b'~' => self.sigil(src, start),
            b'?' if byte(src, start + 1) != b'=' => {
                let name = run(src, run(src, start, |byte| byte == b'?'), is_blank);
                match byte(src, name) {
                    b'\'' => (Class::Macro, self.text(src, name, Class::Atom).1),
                    _ if is_name(src, name) => (Class::Macro, run(src, name, is_word)),
                    _ => (Class::Other, start + 1),
                }
            }
            _ if is_name(src, start) => {
                let end = run(src, start, is_word);
                (if is_atom(src, start) { self.word(src, start, end) } else { Class::Variable }, end)
            }
            _ => match operator(src, start) {
                Some((class, len)) => (class, start + len),
                None => (Class::Other, start + width(src, start)),
            },
        }
    }

    fn word(&mut self, src: &[u8], start: usize, end: usize) -> Class {
        let next = || significant(src, end);
        let class = match &src[start..end] {
            b"fun" => starts_function(src, next()),
            b"maybe" if !takes_body(src, next()) => Class::Atom,
            b"else" if self.open.last() != Some(&Opened::Maybe) => Class::Atom,
            b"catch" if self.valued && self.open.last() == Some(&Opened::Try) => {
                self.open.pop();
                self.open.push(Opened::Block);
                Class::Handlers
            }
            b"not" | b"bnot" => Class::Not,
            b"orelse" => Class::Infix(Level::OrElse),
            b"andalso" => Class::Infix(Level::AndAlso),
            b"bor" | b"bxor" | b"bsl" | b"bsr" | b"or" | b"xor" => Class::Infix(Level::Plus),
            b"div" | b"rem" | b"band" | b"and" => Class::Infix(Level::Times),
            word if is_keyword(word) => Class::Keyword,
            _ => Class::Atom,
        };
        match &src[start..end] {
            b"end" => while self.open.pop() == Some(Opened::Bracket) {},
            _ if class != Class::Keyword => {}
            b"maybe" => self.open.push(Opened::Maybe),
            b"try" => self.open.push(Opened::Try),
            b"case" | b"if" | b"receive" | b"begin" | b"fun" => self.open.push(Opened::Block),
            _ => {}
        }
        class
    }

    /// `"a"`, `'a'`, and from OTP 27 on what stands between lines of `"""`.
    fn text(&mut self, src: &[u8], start: usize, class: Class) -> (Class, usize) {
        let quote = src[start];
        // Only the first of a run of quotes can begin such a text.
        let first = quote == b'"' && (start == 0 || src[start - 1] != quote);
        let quotes = if first { run(src, start, |byte| byte == quote) - start } else { 1 };
        if quotes >= 3 && byte(src, run(src, start + quotes, is_space)) == b'\n' {
            return self.ends(src, start, 0, class, |at| {
                let close = run(src, at + 1, is_space);
                (src[at] == b'\n' && src[close..].starts_with(&src[start..start + quotes])).then_some(close + quotes)
            });
        }
        self.quoted(src, start, true, class)
    }

    fn quoted(&mut self, src: &[u8], start: usize, escapes: bool, class: Class) -> (Class, usize) {
        let quote = match src[start] {
            b'(' => b')',
            b'[' => b']',
            b'{' => b'}',
            b'<' => b'>',
            other => other,
        };
        let mut escaped = false;
        self.ends(src, start, quote, class, |at| {
            let ends = src[at] == quote && !escaped;
            escaped = escapes && src[at] == b'\\' && !escaped;
            ends.then_some(at + 1)
        })
    }

    /// `~b"a"`, `~S(a)`: a capital letter takes every byte as it is. A `~s`
    /// before no text stands for a value that a template is filled with.
    fn sigil(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let open = run(src, start + 1, |byte| byte.is_ascii_alphabetic());
        let verbatim = byte(src, start + 1).is_ascii_uppercase();
        match byte(src, open) {
            b'"' if src[open..].starts_with(b"\"\"\"") => self.text(src, open, Class::Text),
            b'"' | b'\'' | b'(' | b'[' | b'{' | b'<' | b'/' | b'|' | b'`' | b'#' => {
                self.quoted(src, open, !verbatim, Class::Text)
            }
            _ if open > start + 1 => (Class::Constant, open),
            _ => (Class::Other, start + 1),
        }
    }

    /// Where the token that `start` opens ends. Without an end only its line is
    /// broken.
    fn ends(
        &mut self,
        src: &[u8],
        start: usize,
        quote: u8,
        class: Class,
        end: impl FnMut(usize) -> Option<usize>,
    ) -> (Class, usize) {
        if !self.endless.contains(&quote) {
            if let Some(end) = (start + 1..src.len()).find_map(end) {
                return (class, end);
            }
            self.endless.push(quote);
        }
        (Class::Broken, run(src, start, |byte| byte != b'\n'))
    }
}

fn byte(src: &[u8], at: usize) -> u8 {
    src.get(at).copied().unwrap_or(0)
}

fn run(src: &[u8], start: usize, within: impl Fn(u8) -> bool) -> usize {
    let rest = src.get(start..).unwrap_or_default();
    start + rest.iter().position(|byte| !within(*byte)).unwrap_or(rest.len())
}

/// Every control character is a blank.
fn is_blank(byte: u8) -> bool {
    byte <= b' '
}

fn is_space(byte: u8) -> bool {
    is_blank(byte) && byte != b'\n'
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'@') || byte >= 0x80
}

/// The character at `at`, in UTF-8 or in Latin-1.
fn character_at(src: &[u8], at: usize) -> Option<char> {
    let text = src.get(at..at + width(src, at))?;
    Some(std::str::from_utf8(text).ok().and_then(|text| text.chars().next()).unwrap_or(text[0] as char))
}

fn is_name(src: &[u8], at: usize) -> bool {
    let first = byte(src, at);
    if first < 0x80 {
        first.is_ascii_alphabetic() || first == b'_'
    } else {
        character_at(src, at).is_some_and(char::is_alphabetic)
    }
}

fn is_atom(src: &[u8], at: usize) -> bool {
    let first = byte(src, at);
    if first < 0x80 {
        first.is_ascii_lowercase()
    } else {
        character_at(src, at).is_some_and(|first| first.is_alphabetic() && !first.is_uppercase())
    }
}

/// The first byte after `at` that is neither blank nor in a comment.
fn significant(src: &[u8], mut at: usize) -> usize {
    loop {
        at = run(src, at, is_blank);
        if byte(src, at) != b'%' {
            return at;
        }
        at = run(src, at, |byte| byte != b'\n');
    }
}

/// Where a line between two forms ends that no form begins with: the `<<name`
/// or `name>>` around a section of a template. A form that is a binary goes on
/// behind its `>>`, at least with its stop.
fn section_mark(src: &[u8], start: usize) -> Option<usize> {
    let end = run(src, start, |byte| byte != b'\n');
    let line = src[start..end].trim_ascii_end();
    let name = |at: usize| run(line, at, is_word);
    let opens = line.starts_with(b"<<") && is_name(line, 2) && (name(2) == line.len() || line.ends_with(b">>"));
    let closes = is_name(line, 0) && &line[name(0)..] == b">>";
    let placeholder = line.starts_with(b"##") && is_name(line, 2) && name(2) == line.len();
    (opens || closes || placeholder).then_some(end)
}

/// What the `fun` before `next` starts.
fn starts_function(src: &[u8], next: usize) -> Class {
    if byte(src, next) != b'(' {
        let named = is_name(src, next) && !is_atom(src, next);
        let clauses = named && byte(src, significant(src, run(src, next, is_word))) == b'(';
        return if clauses { Class::Keyword } else { Class::Refer };
    }
    let inner = significant(src, next + 1);
    let after = &src[significant(src, inner + 1).min(src.len())..];
    match byte(src, inner) {
        b'(' => Class::FunType,
        b')' if !after.starts_with(b"->") && !after.starts_with(b"when") => Class::FunType,
        _ => Class::Keyword,
    }
}

/// True where the token at `next` starts an expression that a `maybe` can hold.
fn takes_body(src: &[u8], next: usize) -> bool {
    match byte(src, next) {
        b'_' | b'?' | b'"' | b'\'' | b'{' | b'[' | b'#' | b'~' | b'$' | b'0'..=b'9' => true,
        b'<' => byte(src, next + 1) == b'<',
        _ if is_name(src, next) => {
            let word = &src[next..run(src, next, is_word)];
            !matches!(
                word,
                b"orelse" | b"andalso" | b"or" | b"xor" | b"and" | b"div" | b"rem" | b"band" | b"bor" | b"bxor" | b"bsl"
                    | b"bsr" | b"of" | b"end" | b"when" | b"after" | b"else" | b"catch"
            )
        }
        _ => false,
    }
}

fn is_keyword(word: &[u8]) -> bool {
    matches!(
        word,
        b"after" | b"begin" | b"case" | b"catch" | b"else" | b"end" | b"if" | b"maybe" | b"of" | b"receive" | b"try" | b"when"
    )
}

/// `1_000`, `16#FF`, `1.5e-3`, `2#1.01#e-3`
fn number(src: &[u8], start: usize) -> usize {
    let digit = |byte: u8| byte.is_ascii_digit() || byte == b'_';
    let based = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
    let mut whole = run(src, start, digit);
    let base = byte(src, whole) == b'#' && byte(src, whole + 1).is_ascii_alphanumeric();
    if base {
        whole = run(src, whole + 1, based);
    }
    if byte(src, whole) != b'.' || !byte(src, whole + 1).is_ascii_digit() {
        return whole;
    }
    let fraction = if base { run(src, whole + 1, based) } else { run(src, whole + 1, digit) };
    let fraction = fraction + usize::from(base && byte(src, fraction) == b'#');
    if !matches!(byte(src, fraction), b'e' | b'E') {
        return fraction;
    }
    let power = fraction + 1 + usize::from(matches!(byte(src, fraction + 1), b'+' | b'-'));
    if byte(src, power).is_ascii_digit() { run(src, power, digit) } else { fraction }
}

/// Where the character after a `$` ends: `$a`, `$\n`, `$\x{1F600}`, `$\^C`.
fn character(src: &[u8], start: usize) -> usize {
    let wide = |at: usize| (at + width(src, at)).min(src.len());
    if byte(src, start) != b'\\' {
        return wide(start);
    }
    match (byte(src, start + 1), byte(src, start + 2)) {
        (b'x', b'{') => (run(src, start + 3, |byte| byte.is_ascii_hexdigit()) + 1).min(src.len()),
        (b'x', _) => run(src, start + 2, |byte| byte.is_ascii_hexdigit()).min(start + 4),
        (b'^', _) => (start + 3).min(src.len()),
        (b'0'..=b'7', _) => run(src, start + 1, |byte| (b'0'..=b'7').contains(&byte)).min(start + 4),
        _ => wide(start + 1),
    }
}

/// How many bytes the character at `at` takes: one where it is no UTF-8.
fn width(src: &[u8], at: usize) -> usize {
    if byte(src, at) < 0x80 {
        return 1;
    }
    (1..=4).find(|len| src.get(at..at + len).is_some_and(|text| std::str::from_utf8(text).is_ok())).unwrap_or(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tokens of `src` that `wanted` picks, each with its text.
    fn cut(src: &str, wanted: fn(Class) -> bool) -> Vec<&str> {
        let (mut cutter, mut at, mut texts) = (Cutter::default(), 0, Vec::new());
        while at < src.len() {
            let (class, end) = cutter.next(src.as_bytes(), at);
            assert!(end > at, "no progress at {at}");
            if wanted(class) {
                texts.push(&src[at..end]);
            }
            at = end;
        }
        texts
    }

    #[test]
    fn a_point_ends_a_form_only_before_a_blank() {
        assert_eq!(cut("f() -> 1.5, A#r.b, a.\n-b(1).", |class| class == Class::Stop).len(), 2);
        assert_eq!(cut("f(X) -> X -a(1).\n-b(1).\n- c(2).", |class| class == Class::Attribute), ["-b", "- c"]);
    }

    #[test]
    fn a_word_is_a_keyword_where_its_body_follows() {
        let keyword = |class| class == Class::Keyword;
        assert_eq!(cut("maybe ok ?= f() else _ -> maybe end", keyword), ["maybe", "else", "end"]);
        assert_eq!(cut("{maybe, else, X#if.end, #case{}}", keyword), [""; 0]);
        assert_eq!(cut("fun() -> 1 end, fun F(1) -> 2 end", keyword), ["fun", "end", "fun", "end"]);
        assert_eq!(cut("fun f/1, fun M:f/1, fun ?M:f/1", |class| class == Class::Refer).len(), 3);
        assert_eq!(cut("-type t() :: fun((a) -> b) | fun().", |class| class == Class::FunType).len(), 2);
    }

    #[test]
    fn a_catch_opens_the_handlers_of_an_open_try() {
        let handlers = |class| class == Class::Handlers;
        assert_eq!(cut("try f() catch _:_ -> catch g() end", handlers).len(), 1);
        assert_eq!(cut("try catch f() after g() end", handlers).len(), 0);
        assert_eq!(cut("try case a of b -> c end catch _ -> d end", handlers).len(), 1);
    }

    #[test]
    fn a_literal_is_one_token() {
        let value = |class| matches!(class, Class::Constant | Class::Text);
        assert_eq!(cut(r#"$', $\s, $\x{41}, $\", 16#ff, 1.5e-3, 1_000"#, value).len(), 7);
        assert_eq!(cut("\"a\\\"b\" ~s(c) ~S\"d\\\" \"\"\"\n \"e\"\n \"\"\"", value).len(), 4);
        assert_eq!(cut("-define(a, \"b).\nf() -> c.", |class| class == Class::Atom), ["a", "f", "c"]);
    }

    #[test]
    fn a_template_marks_its_sections_between_the_forms() {
        let mark = |class| class == Class::Comment;
        assert_eq!(cut("<<Head\n-module(a).\nHead>>\n<<Rest f/1 >>\nf(X) -> X.\n", mark), ["<<Head", "Head>>", "<<Rest f/1 >>"]);
        assert_eq!(cut("f() ->\n<<A>>.\ng() -> <<\nB>>.\n<<1>>.", mark), [""; 0]);
        assert_eq!(cut("-vsn(~s).", |class| class == Class::Constant), ["~s"]);
    }

    #[test]
    fn a_macro_need_not_close_its_brackets() {
        let unclosed = |class| class == Class::Unclosed;
        assert_eq!(cut("-define(a, f(b).\ng([c) -> d.", unclosed), ["("]);
        assert_eq!(cut("-define(a, {[f(b)]).", unclosed), ["{"]);
    }

    #[test]
    fn a_macro_need_not_close_its_blocks() {
        let unclosed = |class| class == Class::Unclosed;
        assert_eq!(cut("-define(m(X), case X of err(X)).", unclosed), ["case", "of"]);
        assert_eq!(cut("-define(m(X), case X of a -> 1 end).", unclosed), [""; 0]);
        assert_eq!(cut("-define(b, begin).\n-define(e, end).", unclosed), ["begin", "end"]);
        assert_eq!(cut("f(X) -> case X of a -> 1.", unclosed), [""; 0]);
    }
}
