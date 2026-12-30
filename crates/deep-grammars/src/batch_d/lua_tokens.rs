//! Where each Lua token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Lua token is depends on what stands around it: `{` is a table or the
//! argument of a call, `a =` is a field in a table and an assignment in a
//! block, an `end` may close nothing. The cutter has the whole file with its
//! brackets and blocks paired and decides each of these once. Neither reader
//! has to, and both cut a file at the same places.
//!
//! What names nothing that runs is one token: `<const>`, `goto a`, `::a::`.
//! So are `local function` and the whole name in `function a.b:c`.

use super::lua_scan::{level, next, pairs, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// Also the `...` that is read.
    Name,
    /// The `a` of `{a = b}`.
    Key,
    /// A number, `nil`, `true`, `false`.
    Constant,
    Text,
    /// The text of `f "a"`.
    Argument,
    /// Text that never closes.
    Broken,
    /// Also `local function` and `function` before a name.
    Keyword,
    /// `function` without a name.
    Closure,
    /// `<const>`
    Attribute,
    Declared,
    /// The name of a function: `a`, `a.b:c`.
    Routine,
    /// `break`, `goto a`, `::a::`
    Jump,
    Open(Bracket),
    Close(Bracket),
    /// Also the `;` between the fields of a table.
    Comma,
    Semicolon,
    /// The `=` between a key and its value.
    Pair,
    Assign,
    Infix(Level),
    /// An operator before a value.
    Prefix,
    /// Also the `:` of `a:b()`.
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    Params,
    Index,
    /// The `[a]` of `{[a] = b}`.
    Key,
    Table,
    /// `f {a}`
    Fields,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// What each bracket and each word of a block belongs to.
    mates: Vec<usize>,
    /// What is around the token being read: none for a block.
    around: Vec<Option<Bracket>>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    value: bool,
    /// That value can be called or indexed.
    called: bool,
    /// The names that follow are declared: `local a, b`, `for a, b in`.
    declares: bool,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let mut code = Vec::with_capacity(src.len() / 4 + 8);
    let mut gaps = Vec::with_capacity(src.len() / 6 + 8);
    let mut start = 0;
    while start < src.len() {
        let token = next(src, start);
        start = token.end;
        if matches!(token.sort, Sort::Blank | Sort::Comment) { gaps.push(token) } else { code.push(token) }
    }
    let mates = pairs(src, &code);
    let mut all = Vec::with_capacity(code.len() + gaps.len());
    let mut cutter = Cutter {
        src,
        code,
        mates,
        around: Vec::with_capacity(32),
        last: Class::Semicolon,
        value: false,
        called: false,
        declares: false,
    };
    let (mut index, mut gaps) = (0, gaps.into_iter().peekable());
    while index < cutter.code.len() {
        let (class, count) = cutter.class(index);
        cutter.follow(class, index);
        let (start, end) = (cutter.code[index].start, cutter.code[index + count - 1].end);
        while let Some(gap) = gaps.next_if(|gap| gap.start < end) {
            // A comment in `local --[[a]] function` is part of that token.
            if gap.start < start {
                all.push(trivia(gap));
            }
        }
        all.push(Token { class, start, end });
        index += count;
    }
    all.extend(gaps.map(trivia));
    all
}

fn trivia(gap: Raw) -> Token {
    let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
    Token { class, start: gap.start, end: gap.end }
}

/// The words that are no names. `goto` is one in Lua 5.1.
fn is_reserved(word: &[u8]) -> bool {
    matches!(
        word,
        b"and" | b"break" | b"do" | b"else" | b"elseif" | b"end" | b"false" | b"for" | b"function" | b"if" | b"in" | b"local" | b"nil"
            | b"not" | b"or" | b"repeat" | b"return" | b"then" | b"true" | b"until" | b"while"
    )
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn is_name(&self, index: usize) -> bool {
        self.code.get(index).is_some_and(|token| token.sort == Sort::Word) && !is_reserved(self.text(index))
    }

    /// An item of a table begins here.
    fn is_field(&self) -> bool {
        matches!(self.around.last(), Some(Some(Bracket::Table | Bracket::Fields)))
            && matches!(self.last, Class::Comma | Class::Open(Bracket::Table | Bracket::Fields))
    }

    /// A new statement may begin at `index` (inside a block, not expecting an
    /// expression operand).
    fn starts_statement(&self, index: usize) -> bool {
        matches!(self.around.last(), None | Some(None))
            && (self.value
                || matches!(self.last, Class::Semicolon | Class::Jump | Class::Declared | Class::Attribute)
                || (self.last == Class::Keyword
                    && matches!(self.text(index - 1), b"then" | b"else" | b"do" | b"repeat" | b"end")))
    }

    /// What the tokens from `index` on are, and how many of them are one.
    fn class(&mut self, index: usize) -> (Class, usize) {
        match self.code[index].sort {
            Sort::Number => (Class::Constant, 1),
            Sort::Text if self.called => (Class::Argument, 1),
            Sort::Text => (Class::Text, 1),
            Sort::Broken => (Class::Broken, 1),
            Sort::Word => self.word(index),
            Sort::Operator => self.operator(index),
            _ => (Class::Other, 1),
        }
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let (word, after) = (self.text(index), self.text(index + 1));
        let belongs = self.mates[index] != index;
        if self.last == Class::Dot {
            return (Class::Name, 1);
        }
        match word {
            b"local" if after == b"function" => (Class::Keyword, 2),
            // Lua 5.5 declares global names too; outside statement start, `global` is a name.
            b"global" if self.starts_statement(index) && after == b"function" && self.is_name(index + 2) => (Class::Keyword, 2),
            b"global" if self.starts_statement(index) && (self.is_name(index + 1) || after == b"<" && self.text(index + 3) == b">") => {
                (Class::Keyword, 1)
            }
            b"local" | b"for" | b"in" | b"return" | b"if" | b"while" | b"repeat" => (Class::Keyword, 1),
            b"function" if self.is_name(index + 1) => (Class::Keyword, 1),
            b"function" => (Class::Closure, 1),
            b"do" => (Class::Keyword, 1),
            b"then" | b"else" | b"elseif" | b"end" | b"until" => (if belongs { Class::Keyword } else { Class::Other }, 1),
            b"true" | b"false" | b"nil" => (Class::Constant, 1),
            b"not" => (Class::Prefix, 1),
            b"and" | b"or" => (level(word).map_or(Class::Other, Class::Infix), 1),
            b"break" => (Class::Jump, 1),
            b"goto" if self.starts_statement(index) && self.is_name(index + 1) => (Class::Jump, 2),
            _ if self.last == Class::Keyword && self.text(index - 1) == b"function" => {
                let mut end = index + 1;
                while matches!(self.text(end), b"." | b":") && self.is_name(end + 1) {
                    end += 2;
                }
                (Class::Routine, end - index)
            }
            _ if self.around.last() == Some(&Some(Bracket::Params)) => (Class::Declared, 1),
            _ if self.declares && self.last != Class::Declared => (Class::Declared, 1),
            _ if after == b"=" && self.is_field() => (Class::Key, 1),
            _ => (Class::Name, 1),
        }
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let op = self.text(index);
        let class = match op {
            b"(" | b"[" | b"{" if self.mates[index] == index => Class::Other,
            b"(" if matches!(self.last, Class::Routine | Class::Closure) => Class::Open(Bracket::Params),
            b"(" => Class::Open(if self.called { Bracket::Call } else { Bracket::Group }),
            b"[" if self.called => Class::Open(Bracket::Index),
            b"[" if self.is_field() => Class::Open(Bracket::Key),
            b"{" => Class::Open(if self.called { Bracket::Fields } else { Bracket::Table }),
            b")" | b"]" | b"}" if self.mates[index] != index => match self.around.last() {
                Some(Some(bracket)) => Class::Close(*bracket),
                _ => Class::Other,
            },
            b"::" if self.is_name(index + 1) && self.text(index + 2) == b"::" => return (Class::Jump, 3),
            b"<" if self.declares && self.is_name(index + 1) && self.text(index + 2) == b">" => return (Class::Attribute, 3),
            b"," => Class::Comma,
            b";" if matches!(self.around.last(), Some(Some(Bracket::Table | Bracket::Fields))) => Class::Comma,
            b";" => Class::Semicolon,
            b"." | b":" if self.is_word(index + 1) => Class::Dot,
            b"..." if self.around.last() == Some(&Some(Bracket::Params)) => Class::Declared,
            b"..." => Class::Name,
            b"=" if matches!(self.last, Class::Key | Class::Close(Bracket::Key)) => Class::Pair,
            b"=" => Class::Assign,
            b"#" => Class::Prefix,
            b"-" | b"~" if !self.value => Class::Prefix,
            _ => level(op).map_or(Class::Other, Class::Infix),
        };
        (class, 1)
    }

    fn is_word(&self, index: usize) -> bool {
        self.code.get(index).is_some_and(|token| token.sort == Sort::Word)
    }

    /// What `class`, the token at `index`, means for the next one.
    fn follow(&mut self, class: Class, index: usize) {
        self.called = match class {
            Class::Name | Class::Argument => true,
            Class::Close(bracket) => matches!(bracket, Bracket::Group | Bracket::Call | Bracket::Index | Bracket::Fields),
            _ => false,
        };
        self.value = self.called || matches!(class, Class::Constant | Class::Text | Class::Broken | Class::Close(Bracket::Table));
        let word = self.text(index);
        self.declares = match class {
            Class::Keyword => matches!(word, b"local" | b"global" | b"for") && self.text(index + 1) != b"function",
            Class::Declared | Class::Comma | Class::Attribute => self.declares,
            _ => false,
        };
        match class {
            Class::Open(bracket) => self.around.push(Some(bracket)),
            Class::Close(_) => drop(self.around.pop()),
            // The words that open a block of their own.
            Class::Closure => self.around.push(None),
            Class::Keyword => match word {
                b"function" | b"if" | b"while" | b"for" | b"repeat" => self.around.push(None),
                b"local" | b"global" if self.text(index + 1) == b"function" => self.around.push(None),
                b"do" if self.mates[index] >= index => self.around.push(None),
                b"end" | b"until" => {
                    self.around.pop();
                    // A closure is a value.
                    self.value = self.text(self.mates[index]) == b"function";
                }
                _ => {}
            },
            _ => {}
        }
        self.last = class;
    }
}

#[cfg(test)]
mod tests {
    use super::{cut, Class};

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
        let src = "local --[[a]] function b(c, ...) return {[c] = 1; d = 2} end ) ] } end ( [ {";
        let tokens = cut(src.as_bytes());
        assert_eq!(tokens.first().map(|token| token.start), Some(0));
        assert_eq!(tokens.last().map(|token| token.end), Some(src.len()));
        assert!(tokens.windows(2).all(|pair| pair[0].end == pair[1].start));
    }

    #[test]
    fn a_bracket_opens_what_stands_before_it() {
        assert_eq!(opened("a(b)[c]{d}; (e){f = {}}"), "Call Index Fields Group Fields Table");
        assert_eq!(opened("local a = {[b] = c[d]} function e.f(g) end"), "Table Key Index Params");
        // A table, a text and a closure cannot be called: a statement begins.
        assert_eq!(opened("a = {} (b or c)() d = 'e' (f)() g = function() end (h)()"), "Table Group Call Group Call Params Group Call");
    }

    #[test]
    fn a_name_is_declared_where_a_statement_says_so() {
        let src = "local a <const>, b = c, d for e, f in g do end function h.i:j(k, ...) end local function l() end";
        assert_eq!(only(src, &[Class::Declared]), ["a", "b", "e", "f", "k", "..."]);
        assert_eq!(only(src, &[Class::Routine]), ["h.i:j", "l"]);
        assert_eq!(only(src, &[Class::Attribute]), ["<const>"]);
        assert_eq!(only("a < b > c", &[Class::Attribute]), [""; 0]);
    }

    #[test]
    fn a_field_is_named_only_in_a_table() {
        let src = "a = {b = 1, c == d; e = function(f) g, h = 2, 3 end}";
        assert_eq!(only(src, &[Class::Key]), ["b", "e"]);
        assert_eq!(only(src, &[Class::Assign, Class::Pair]), ["=", "=", "=", "="]);
        assert_eq!(only(src, &[Class::Assign]), ["=", "="]);
    }

    #[test]
    fn what_belongs_to_nothing_is_no_token_of_the_language() {
        assert_eq!(only("end a = 1 ) then until b ( c", &[Class::Other]), ["end", ")", "then", "until", "("]);
        assert_eq!(only("goto a ::a:: goto = 1 break global b", &[Class::Jump]), ["goto a", "::a::", "break"]);
        assert_eq!(only("global b; global = 1", &[Class::Declared, Class::Name]), ["b", "global"]);
    }

    #[test]
    fn global_and_goto_in_expression_position_stay_names() {
        let src = "local x = global\nfoo()\nlocal y = goto\nbar()\nlocal z = global < b > c\n";
        assert_eq!(only(src, &[Class::Name]), ["global", "foo", "goto", "bar", "global", "b", "c"]);
        assert_eq!(only(src, &[Class::Jump]), [""; 0]);
        assert_eq!(only(src, &[Class::Attribute]), [""; 0]);
        let stmt = "global <const> a = 1\nglobal function f() if a then goto done end end\n";
        assert_eq!(only(stmt, &[Class::Attribute]), ["<const>"]);
        assert_eq!(only(stmt, &[Class::Declared]), ["a"]);
        assert_eq!(only(stmt, &[Class::Routine]), ["f"]);
        assert_eq!(only(stmt, &[Class::Jump]), ["goto done"]);
    }

    #[test]
    fn a_minus_after_a_value_stands_between_two() {
        assert_eq!(only("a - -b * -c ~ ~d, #e - 1", &[Class::Prefix]), ["-", "-", "~", "#"]);
    }
}
