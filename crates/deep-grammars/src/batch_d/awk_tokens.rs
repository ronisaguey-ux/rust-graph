//! Where each Awk token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What an Awk token is depends on what stands around it: a `>` compares, and
//! after `print` it names a file; a `(` right after a name calls it, after a
//! blank it only does so if the name is a function; a line end closes a
//! statement if there is one. The cutter has the whole file with its brackets
//! paired, so it looks at what follows and decides each of these once. Neither
//! reader has to, and both cut a file at the same places.

use std::collections::HashSet;

use super::awk_scan::{is_reserved, level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Also a line end that closes nothing.
    Blank,
    Comment,
    /// `@include "a"`, `@load "a"`, `@namespace "a"`
    Directive,
    Name,
    /// `length` without what it measures.
    Bare,
    /// A number, a string, a pattern, a jump: names nothing.
    Constant,
    /// Text that never closes.
    Broken,
    Keyword,
    Getline,
    /// The name of a parameter.
    Declared,
    /// The name of a function.
    Routine,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// A `;`, or the line end after a statement.
    End,
    /// The `in` of `for (a in b)`.
    Within,
    /// The `:` of `case a:`.
    Colon,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    Assign,
    Infix(Level),
    /// `a | getline`
    Pipe,
    /// `getline < a`
    Input,
    /// `print > a`, `print | a`
    Redirect,
    /// `!`, `-`, `++`, and the `@` of a call through a name.
    Prefix,
    /// `$`
    Field,
    Postfix,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    Params,
    /// What an `if`, a `while` or a `for` tests.
    Head,
    /// `(a in b)` after `for`
    Each,
    Index,
    Block,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// The block has the cases of a `switch`.
    cases: bool,
    /// A `case` waits for its `:`.
    label: bool,
    /// What is read is given to `print`.
    prints: bool,
    /// The next `<` says where a `getline` reads from.
    reads: bool,
    /// The next `(` calls what an `@` stands before.
    calls: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
}

impl Frame {
    fn new(bracket: Bracket, open: usize, cases: bool) -> Frame {
        Frame { bracket, open, cases, label: false, prints: false, reads: false, calls: false, choices: 0 }
    }
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    /// The functions of the file.
    routines: HashSet<&'a [u8]>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// What has to follow the last word, if that is known.
    head: Option<Bracket>,
    /// The next `{` opens the cases of a `switch`.
    cases: bool,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let mut all = Vec::new();
    cut_into(src, &mut all);
    all
}

/// Fills `all` with all tokens of `src`, reusing its capacity across files.
pub fn cut_into(src: &[u8], all: &mut Vec<Token>) {
    all.clear();
    let raw = scan(src);
    let mut code = Vec::with_capacity(raw.len());
    for &token in &raw {
        if !matches!(token.sort, Sort::Blank | Sort::Comment) {
            code.push(token);
        }
    }
    let mates = pairs(src, &code);
    let text = |token: &Raw| &src[token.start..token.end];
    let routines = code.windows(2).filter(|pair| pair[1].sort == Sort::Word && matches!(text(&pair[0]), b"function" | b"func"));
    let routines = routines.map(|pair| text(&pair[1])).collect();
    let mut frames = Vec::with_capacity(16);
    frames.push(Frame::new(Bracket::Block, usize::MAX, false));
    let mut cutter = Cutter { src, code, mates, routines, frames, last: Class::End, operand: false, head: None, cases: false };
    let mut index = 0;
    all.reserve(raw.len());
    for token in raw {
        let class = match token.sort {
            Sort::Blank => Class::Blank,
            Sort::Comment => Class::Comment,
            _ => {
                let class = cutter.class(index);
                cutter.follow(class, index);
                index += 1;
                class
            }
        };
        all.push(Token { class, start: token.start, end: token.end });
    }
}

/// The functions that may stand apart from their arguments: `length (a)`.
fn is_builtin(word: &[u8]) -> bool {
    let word = word.strip_prefix(b"awk::").unwrap_or(word);
    matches!(
        word,
        b"and" | b"asort" | b"asorti" | b"atan2" | b"bindtextdomain" | b"close" | b"compl" | b"cos" | b"dcgettext" | b"dcngettext"
            | b"exp" | b"fflush" | b"gensub" | b"gsub" | b"index" | b"int" | b"isarray" | b"length" | b"log" | b"lshift" | b"match"
            | b"mkbool" | b"mktime" | b"or" | b"patsplit" | b"rand" | b"rshift" | b"sin" | b"split" | b"sprintf" | b"sqrt" | b"srand"
            | b"strftime" | b"strtonum" | b"sub" | b"substr" | b"system" | b"systime" | b"tolower" | b"toupper" | b"typeof" | b"xor"
    )
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn sort(&self, index: usize) -> Option<Sort> {
        self.code.get(index).map(|token| token.sort)
    }

    fn top(&self) -> &Frame {
        self.frames.last().expect("the file has a frame")
    }

    fn top_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("the file has a frame")
    }

    /// The index at or after `index` where a line has something.
    fn past_lines(&self, mut index: usize) -> usize {
        while self.sort(index) == Some(Sort::Line) {
            index += 1;
        }
        index
    }

    /// What the token at `index` is.
    fn class(&mut self, index: usize) -> Class {
        match self.code[index].sort {
            Sort::Line => self.line(),
            Sort::Word => self.word(index),
            Sort::Number | Sort::Text | Sort::Pattern => Class::Constant,
            Sort::Broken => Class::Broken,
            Sort::Directive => Class::Directive,
            Sort::Operator => self.operator(index),
            _ => Class::Other,
        }
    }

    /// A line end closes the statement before it, but in brackets, after an
    /// operator and before the body of a clause.
    fn line(&self) -> Class {
        // `return`, but not `else`.
        let whole = self.last == Class::Getline || self.last == Class::Keyword && self.head.is_none();
        let closes = self.top().bracket == Bracket::Block && (self.operand || whole);
        if closes { Class::End } else { Class::Blank }
    }

    fn word(&mut self, index: usize) -> Class {
        let (word, after) = (self.text(index), self.text(index + 1));
        if index > 0 && matches!(self.text(index - 1), b"function" | b"func") {
            return Class::Routine;
        }
        self.head = None;
        if self.top().bracket == Bracket::Params {
            return Class::Declared;
        }
        let before = |wanted: &[u8]| self.text(self.past_lines(index + 1)) == wanted;
        match word {
            b"break" | b"continue" | b"next" | b"nextfile" => Class::Constant,
            b"getline" => Class::Getline,
            b"in" if self.within(index) => Class::Within,
            b"in" => Class::Infix(Level::In),
            b"if" | b"while" => {
                self.head = Some(Bracket::Head);
                Class::Keyword
            }
            b"for" => {
                self.head = Some(if self.walks(index + 1) { Bracket::Each } else { Bracket::Head });
                Class::Keyword
            }
            b"switch" if after == b"(" && self.text(self.past_lines(self.mates[index + 1] + 1)) == b"{" => {
                (self.head, self.cases) = (Some(Bracket::Head), true);
                Class::Keyword
            }
            b"case" | b"default" if self.top().cases => {
                self.top_mut().label = true;
                Class::Keyword
            }
            b"BEGINFILE" | b"ENDFILE" if before(b"{") => {
                self.head = Some(Bracket::Block);
                Class::Keyword
            }
            b"BEGIN" | b"END" | b"else" | b"do" | b"function" | b"func" | b"delete" => {
                self.head = Some(Bracket::Block);
                Class::Keyword
            }
            _ if is_reserved(word) => Class::Keyword,
            b"length" | b"awk::length" if after != b"(" => Class::Bare,
            _ => Class::Name,
        }
    }

    /// True if the `(` at `open` holds `a in b`.
    fn walks(&self, open: usize) -> bool {
        let (end, mut index, mut found) = (self.mates.get(open).copied().unwrap_or(open), open + 1, false);
        while index < end {
            found |= self.text(index) == b"in";
            if self.text(index) == b";" {
                return false;
            }
            index = self.mates[index].max(index) + 1;
        }
        found
    }

    /// True for the `in` at `index` after which stands what a `for` walks.
    fn within(&self, index: usize) -> bool {
        let (bracket, open) = (self.top().bracket, self.top().open);
        bracket == Bracket::Each && (open + 1..index).all(|before| self.text(before) != b"in")
    }

    /// True if what the `(` at `open` holds is all that a `print` is given.
    fn is_given(&self, open: usize) -> bool {
        let after = self.mates[open] + 1;
        match self.text(after) {
            b"" | b";" | b"}" | b">" | b">>" => true,
            b"|" | b"|&" => self.text(self.past_lines(after + 1)) != b"getline",
            _ => self.sort(after) == Some(Sort::Line),
        }
    }

    fn operator(&mut self, index: usize) -> Class {
        let op = self.text(index);
        match op {
            b"(" | b"[" if self.mates[index] == index => Class::Other,
            b"(" | b"[" | b"{" => self.open(index),
            b")" | b"]" | b"}" => self.close(index),
            b"," => Class::Comma,
            b";" => Class::End,
            b"?" => Class::Choice,
            b":" if self.top().choices > 0 => Class::Otherwise,
            b":" if self.top().label => Class::Colon,
            b"|" | b"|&" if self.text(self.past_lines(index + 1)) == b"getline" => Class::Pipe,
            b"|" | b"|&" | b">>" => Class::Redirect,
            b">" if self.top().prints => Class::Redirect,
            b"<" if self.top().reads => Class::Input,
            b"$" => Class::Field,
            b"++" | b"--" => if self.operand { Class::Postfix } else { Class::Prefix },
            b"!" | b"@" => Class::Prefix,
            b"-" | b"+" if !self.operand => Class::Prefix,
            _ => match level(op) {
                Some(level) => Class::Infix(level),
                None if op.ends_with(b"=") => Class::Assign,
                None => Class::Other,
            },
        }
    }

    fn open(&mut self, index: usize) -> Class {
        let (head, calls) = (self.head.take(), std::mem::take(&mut self.top_mut().calls));
        let word = if index > 0 { self.text(index - 1) } else { b"" };
        let bracket = match self.text(index) {
            b"{" => Bracket::Block,
            b"[" => Bracket::Index,
            _ => match (self.last, head) {
                (Class::Keyword, Some(head @ (Bracket::Head | Bracket::Each))) => head,
                (Class::Routine, _) => Bracket::Params,
                (Class::Keyword, _) if matches!(word, b"print" | b"printf") && self.is_given(index) => Bracket::Call,
                (Class::Name, _) => {
                    let near = self.code[index - 1].end == self.code[index].start;
                    if near || calls || is_builtin(word) || self.routines.contains(word) { Bracket::Call } else { Bracket::Group }
                }
                _ if calls && self.operand => Bracket::Call,
                _ => Bracket::Group,
            },
        };
        // `@a[b](c)`
        self.top_mut().calls = calls && bracket == Bracket::Index;
        let cases = bracket == Bracket::Block && std::mem::take(&mut self.cases);
        self.frames.push(Frame::new(bracket, index, cases));
        Class::Open(bracket)
    }

    fn close(&mut self, index: usize) -> Class {
        let open = self.mates[index];
        if open == index {
            return Class::Other;
        }
        // What was left open in it ends here too.
        while self.frames.len() > 1 {
            let Some(frame) = self.frames.pop() else { break };
            if frame.open == open {
                return Class::Close(frame.bracket);
            }
        }
        Class::Other
    }

    /// What `class`, the token at `index`, means for the next one.
    fn follow(&mut self, class: Class, index: usize) {
        if class == Class::Blank {
            return;
        }
        self.operand = match class {
            Class::Name | Class::Bare | Class::Constant | Class::Broken | Class::Postfix => true,
            Class::Close(bracket) => matches!(bracket, Bracket::Group | Bracket::Call | Bracket::Index),
            _ => false,
        };
        self.last = class;
        if class != Class::Keyword {
            self.head = None;
        }
        let (word, piped) = (self.text(index), index > 0 && matches!(self.text(index - 1), b"|" | b"|&"));
        let top = self.top_mut();
        match class {
            Class::Keyword if matches!(word, b"print" | b"printf") => top.prints = true,
            Class::Getline => top.reads = !piped,
            Class::Prefix if word == b"@" => top.calls = true,
            Class::Choice => top.choices += 1,
            Class::Otherwise => top.choices -= 1,
            Class::Colon => top.label = false,
            Class::End | Class::Close(Bracket::Block) => {
                (top.label, top.prints, top.reads, top.calls, top.choices) = (false, false, false, false, 0);
            }
            Class::Input | Class::Comma | Class::Assign | Class::Infix(_) | Class::Pipe | Class::Redirect => top.reads = false,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{cut, Bracket, Class};

    /// The tokens of `src` whose class is one of `wanted`.
    fn only(src: &str, wanted: &[Class]) -> Vec<String> {
        let found = cut(src.as_bytes()).into_iter().filter(|token| wanted.contains(&token.class));
        found.map(|token| src[token.start..token.end].to_string()).collect()
    }

    /// The brackets that `src` opens.
    fn opened(src: &str) -> String {
        let found = cut(src.as_bytes()).into_iter().filter_map(|token| match token.class {
            Class::Open(bracket) => Some(format!("{bracket:?}")),
            _ => None,
        });
        found.collect::<Vec<String>>().join(" ")
    }

    #[test]
    fn the_tokens_cover_the_file() {
        let src = "@include \"a\"\nfunction f(a) { print a > \"b\" # c\n} ( [ { \"d\ne & \\";
        let tokens = cut(src.as_bytes());
        assert_eq!(tokens.first().map(|token| token.start), Some(0));
        assert_eq!(tokens.last().map(|token| token.end), Some(src.len()));
        assert!(tokens.windows(2).all(|pair| pair[0].end == pair[1].start));
    }

    #[test]
    fn a_line_end_closes_what_stands_before_it() {
        let ends = |src: &str| only(src, &[Class::End]).len();
        assert_eq!(ends("{ a = 1\n\n b\n }"), 2);
        assert_eq!(ends("{ a = 1 +\n 2,\n 3 ||\n 4 }"), 0);
        assert_eq!(ends("{\n if (a)\n b\n else\n c\n }"), 2);
        assert_eq!(ends("{ do\n a\n while (b)\n }"), 1);
        assert_eq!(ends("{ else return\n getline\n next\n }\n"), 3);
        assert_eq!(ends("BEGIN\n{ }\nfunction f(a)\n{ f(a,\n b\n ) }"), 0);
        assert_eq!(ends("/a/\n{ b }"), 1);
    }

    #[test]
    fn a_name_calls_the_bracket_after_it() {
        assert_eq!(opened("{ f(a); g (a); length (a); a[1] (b); \"a\" (b); (a)(b) }"), "Block Call Group Call Index Group Group Group Group");
        assert_eq!(opened("function g (a) { g (a) }"), "Params Block Call");
        assert_eq!(opened("{ @f (a); @a[b](c); a[b](c) }"), "Block Call Index Call Index Group");
        assert_eq!(only("{ length; length > 1; length(a) }", &[Class::Bare]), ["length", "length"]);
    }

    #[test]
    fn a_print_is_given_the_bracket_that_is_all_of_it() {
        assert_eq!(opened("{ print(a, b) > c; print (a)(b); print (a) b; printf(a) | b\n print(a) }"), "Block Call Group Group Group Call Call");
        assert_eq!(only("{ print a > b; a > b; print a[b > c], (b > c) >> d; print | e }", &[Class::Redirect]), [">", ">>", "|"]);
    }

    #[test]
    fn getline_reads_from_one_thing() {
        assert_eq!(only("{ getline a < b < c; getline a[1] < b; a | getline b < c }", &[Class::Input]), ["<", "<"]);
        assert_eq!(only("{ print a | getline; a |& getline b; print a | b }", &[Class::Pipe]), ["|", "|&"]);
    }

    #[test]
    fn a_for_walks_or_counts() {
        assert_eq!(opened("{ for (a in b) c; for (a = 1; (a in b); a++) c; for (;;) d }"), "Block Each Head Group Head");
        assert_eq!(only("{ for (a in b) if (c in d) e }", &[Class::Within]), ["in"]);
    }

    #[test]
    fn the_cases_of_a_switch_are_words_only_there() {
        let src = "{ switch (a) { case /b/: c ? d : e; default: f } default = case; switch = 1 }";
        assert_eq!(only(src, &[Class::Keyword]), ["switch", "case", "default"]);
        assert_eq!(only(src, &[Class::Colon]), [":", ":"]);
        assert_eq!(only(src, &[Class::Otherwise]), [":"]);
        assert_eq!(cut(b"BEGINFILE { }")[0].class, Class::Keyword);
        assert_eq!(cut(b"BEGINFILE = 1")[0].class, Class::Name);
    }

    #[test]
    fn names_are_declared_in_a_function() {
        let src = "func a::f(b, c) { print b }";
        assert_eq!(only(src, &[Class::Routine, Class::Declared]), ["a::f", "b", "c"]);
        assert!(cut(src.as_bytes()).iter().any(|token| token.class == Class::Close(Bracket::Params)));
    }

    #[test]
    fn awk_namespace_builtins_keep_builtin_classification() {
        assert_eq!(opened("{ awk::split (s, a); awk::length (x) }"), "Block Call Call");
        assert_eq!(only("{ awk::length; awk::length(x) }", &[Class::Bare]), ["awk::length"]);
    }
}
