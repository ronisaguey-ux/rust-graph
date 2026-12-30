//! Where each Julia token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Julia token is depends on what stands around it. `'` transposes or
//! opens a character, `end` closes a block or is the last index, `:` makes a
//! range, a symbol or the other half of `a ? b : c`, and a space separates the
//! elements of `[a -b]` and the arguments of a macro. The cutter keeps the open
//! brackets and blocks and decides each of these once, so neither reader has
//! to and both cut a file at the same places.

use super::julia_operators::{operator, spelled, Level, Operator};
use super::julia_scan::{
    at, blanks_end, character_end, comment_end, is_blank, is_triple, macro_text_end, next_code, next_word, number_end,
    starts_word, text_stop, word_end, Stop,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A line break that ends a statement or a row of an array.
    Newline,
    /// A space between two elements of an array.
    Space,
    /// A space before an argument of a macro.
    Argument,
    /// A name, or an operator that stands where a value does: `map(+, xs)`.
    Name,
    /// `@time`, `@Base.time`, `@.`
    MacroName,
    /// `:name`, `:+`, `:end`
    Symbol,
    /// `true`, `nothing`, the `:` of `x[:, 1]`, the `end` of `x[end]`.
    Constant,
    Number,
    /// A number that multiplies what it touches: the `2` of `2x`.
    Coefficient,
    /// A string, a character or a command with no code in it.
    Text,
    /// Text that never closes.
    Broken,
    Keyword,
    /// The `for` and the `if` of a comprehension.
    Clause,
    Open(Bracket),
    Close(Bracket),
    /// Between the items of a bracket.
    Comma,
    /// Outside any bracket, where it makes a tuple or goes on with a header.
    BareComma,
    /// The comma of `x, = pair`.
    LastComma,
    Semicolon,
    Dot,
    /// The dots an import path starts with.
    Dots,
    Infix(Level),
    Prefix,
    /// `::`, between a value and its type or before a type alone.
    Typed,
    Where,
    /// `->`
    Lambda,
    /// `...`
    Splat,
    /// The `'` after a value.
    Adjoint,
    Question,
    /// The `:` that answers a `?`.
    Otherwise,
    /// The `:` before quoted code: `:(a + b)`.
    Quote,
    Dollar,
    /// The delimiter that opens a string with code in it.
    StringOpen,
    StringText,
    /// `$name` in a string.
    StringName,
    StringClose,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// `(a)`
    Group,
    /// `f(a)`
    Call,
    /// `[a]`
    Array,
    /// `x[a]`
    Index,
    /// `{a}`
    Brace,
    /// `T{a}`
    Curly,
    /// `$(a)` in a string.
    Field,
}

impl Bracket {
    fn closer(self) -> u8 {
        match self {
            Bracket::Group | Bracket::Call | Bracket::Field => b')',
            Bracket::Array | Bracket::Index => b']',
            Bracket::Brace | Bracket::Curly => b'}',
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// The file, or a block that `end` closes.
    Block,
    Bracket(Bracket),
    /// A string with code in it: its quote, and whether there are three.
    Text(u8, bool),
}

struct Frame {
    scope: Scope,
    /// `end` is an index here: an `x[` is open and no block inside it is.
    index: bool,
    /// The arguments of a macro are being read.
    macros: bool,
    /// The names of an `import` or an `export` are being read.
    names: bool,
    /// What `macros` was at each `?` that waits for its `:`.
    ternaries: Vec<bool>,
}

/// What the last token asks of the next one.
#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Nothing,
    /// `.`: a name follows, whatever it spells.
    Dot,
    For,
    /// `abstract` and `primitive`: the word `type` follows.
    Type,
    /// `begin`, `else`, `return`: a line break after it counts.
    Header,
    /// The name of a macro: a value follows, even one named `in` or `where`.
    Macro,
}

pub struct Cutter {
    frames: Vec<Frame>,
    /// How many blocks are open.
    blocks: usize,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// A blank stands before the next token.
    spaced: bool,
    after: After,
}

impl Default for Cutter {
    fn default() -> Self {
        let file = Frame { scope: Scope::Block, index: false, macros: false, names: false, ternaries: Vec::new() };
        Cutter { frames: vec![file], blocks: 0, operand: false, spaced: true, after: After::Nothing }
    }
}

impl Cutter {
    /// The token at `start`, which is where the last one ended.
    pub fn next(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let (class, end) = self.cut(src, start);
        let word = &src[start..end];
        if !matches!(class, Class::Blank | Class::Comment) {
            self.after = match (class, word) {
                (Class::Dot, _) => After::Dot,
                (Class::Keyword | Class::Clause, b"for") => After::For,
                (Class::Keyword, b"abstract" | b"primitive") => After::Type,
                (Class::Keyword, b"begin" | b"else" | b"try" | b"quote" | b"finally" | b"catch" | b"let" | b"do" | b"return"
                    | b"typegroup") => {
                    After::Header
                }
                (Class::MacroName, _) => After::Macro,
                _ => After::Nothing,
            };
            self.operand = match class {
                Class::Name | Class::MacroName | Class::Symbol | Class::Constant | Class::Number | Class::Text => true,
                Class::Broken | Class::Close(_) | Class::Splat | Class::Adjoint | Class::LastComma | Class::StringClose => true,
                Class::Keyword => matches!(word, b"end" | b"break" | b"continue"),
                _ => false,
            };
        }
        self.spaced = matches!(class, Class::Blank | Class::Comment | Class::Newline | Class::Space | Class::Argument);
        (class, end)
    }

    fn top(&mut self) -> &mut Frame {
        // The frame of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    fn push(&mut self, scope: Scope) {
        let index = match scope {
            Scope::Block => false,
            Scope::Bracket(Bracket::Index) => true,
            _ => self.top().index,
        };
        self.blocks += usize::from(scope == Scope::Block);
        self.frames.push(Frame { scope, index, macros: false, names: false, ternaries: Vec::new() });
    }

    fn open(&mut self, bracket: Bracket, end: usize) -> (Class, usize) {
        self.push(Scope::Bracket(bracket));
        (Class::Open(bracket), end)
    }

    /// Ends what a line, a `;` or the next part of a block ends.
    fn settle(&mut self) {
        let top = self.top();
        (top.macros, top.names) = (false, false);
        top.ternaries.clear();
    }

    fn cut(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        if let Scope::Text(quote, triple) = self.top().scope {
            return self.text(src, start, quote, triple);
        }
        let touches = self.operand && !self.spaced;
        let one = start + 1;
        match at(src, start) {
            byte if is_blank(byte) => {
                let end = blanks_end(src, start);
                (self.separator(src, end).unwrap_or(Class::Blank), end)
            }
            b'\n' => self.newline(src, start),
            b'#' => (Class::Comment, comment_end(src, start)),
            0xef if start == 0 && src.starts_with(b"\xef\xbb\xbf") => (Class::Blank, 3),
            b'"' | b'`' => self.string(src, start),
            b'\'' if touches => (Class::Adjoint, one),
            b'\'' => character_end(src, start).map_or((Class::Broken, one), |end| (Class::Text, end)),
            b'0'..=b'9' => self.number(src, start),
            b'.' if !touches && at(src, one).is_ascii_digit() => self.number(src, start),
            b'@' => self.macro_name(src, start),
            b'(' if touches || self.after == After::Dot => self.open(Bracket::Call, one),
            b'(' => self.open(Bracket::Group, one),
            b'[' => self.open(if touches { Bracket::Index } else { Bracket::Array }, one),
            b'{' => self.open(if touches { Bracket::Curly } else { Bracket::Brace }, one),
            byte @ (b')' | b']' | b'}') => (self.close(byte), one),
            b',' => {
                if self.top().scope == Scope::Block {
                    let next = blanks_end(src, one);
                    let last = at(src, next) == b'=' && !matches!(at(src, next + 1), b'=' | b'>');
                    return (if last { Class::LastComma } else { Class::BareComma }, one);
                }
                self.settle();
                (Class::Comma, one)
            }
            b';' => {
                self.settle();
                (Class::Semicolon, one)
            }
            _ if starts_word(src, start) => self.word(src, start),
            _ => self.operator(src, start),
        }
    }

    fn close(&mut self, byte: u8) -> Class {
        let Scope::Bracket(bracket) = self.top().scope else { return Class::Other };
        self.frames.pop();
        if bracket.closer() == byte { Class::Close(bracket) } else { Class::Other }
    }

    /// A line break ends a statement in a block and a row in an array, when
    /// what stands before it is complete.
    fn newline(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = start + 1;
        if !self.operand && self.after != After::Header {
            return (Class::Blank, end);
        }
        let next = next_code(src, end);
        let waits = !self.top().ternaries.is_empty();
        match self.top().scope {
            Scope::Block if waits && at(src, next) == b':' => return (Class::Blank, next),
            Scope::Block => {}
            Scope::Bracket(Bracket::Array | Bracket::Index)
                if !matches!(at(src, next), 0 | b']' | b',' | b';') && !matches!(next_word(src, next), b"for" | b"if") => {}
            _ => {
                self.top().macros = false;
                return (Class::Blank, next);
            }
        }
        self.settle();
        (Class::Newline, end)
    }

    /// What the blank that ends at `next` separates, if anything.
    fn separator(&mut self, src: &[u8], next: usize) -> Option<Class> {
        let operand = self.operand;
        let first = self.after == After::Macro;
        let top = self.top();
        let class = match top.scope {
            _ if !operand || top.names => return None,
            _ if top.macros => Class::Argument,
            Scope::Bracket(Bracket::Array | Bracket::Index) => Class::Space,
            _ => return None,
        };
        let starts = match at(src, next) {
            b'"' | b'`' | b'\'' | b'(' | b'[' | b'{' | b'@' | b'$' | b'0'..=b'9' => true,
            b'.' if at(src, next + 1).is_ascii_digit() => true,
            b':' => top.ternaries.is_empty() && !matches!(at(src, next + 1), b' ' | b'\t' | b'\n' | b'\r' | b':' | b'='),
            _ if starts_word(src, next) => match &src[next..word_end(src, next)] {
                b"in" | b"isa" | b"where" => first,
                b"do" | b"end" | b"else" | b"elseif" | b"catch" | b"finally" => false,
                b"for" | b"if" => top.scope == Scope::Block,
                _ => true,
            },
            _ => operator(src, next).is_some_and(|found| {
                let after = at(src, next + found.length);
                found.prefix && !is_blank(after) && after != b'\n'
            }),
        };
        starts.then_some(class)
    }

    fn number(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = number_end(src, start);
        let multiplies = at(src, end) == b'(' || starts_word(src, end);
        (if multiplies { Class::Coefficient } else { Class::Number }, end)
    }

    fn macro_name(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let mut end = start + 1;
        if at(src, end) == b'.' {
            end += 1;
        }
        end = word_end(src, end);
        while at(src, end) == b'.' && starts_word(src, end + 1) {
            end = word_end(src, end + 1);
        }
        if !matches!(at(src, end), b'(' | b'[' | b'{') {
            self.top().macros = true;
        }
        (Class::MacroName, end)
    }

    fn string(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let triple = is_triple(src, start);
        let open = start + if triple { 3 } else { 1 };
        match text_stop(src, open, src[start], triple, true) {
            Stop::Close(end) => (Class::Text, end),
            Stop::Code(_) => {
                self.push(Scope::Text(src[start], triple));
                (Class::StringOpen, open)
            }
            Stop::End => (Class::Broken, src.len()),
        }
    }

    /// The inside of a string with code in it.
    fn text(&mut self, src: &[u8], start: usize, quote: u8, triple: bool) -> (Class, usize) {
        let close = if triple { 3 } else { 1 };
        match text_stop(src, start, quote, triple, true) {
            Stop::Close(end) if end == start + close => {
                self.frames.pop();
                (Class::StringClose, end)
            }
            Stop::Close(end) => (Class::StringText, end - close),
            Stop::Code(at_code) if at_code > start => (Class::StringText, at_code),
            Stop::Code(_) if at(src, start + 1) == b'(' => self.open(Bracket::Field, start + 2),
            Stop::Code(_) => (Class::StringName, word_end(src, start + 1)),
            Stop::End => (Class::Broken, src.len()),
        }
    }

    fn word(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let end = word_end(src, start);
        let word = &src[start..end];
        let next = at(src, end);
        if self.after == After::Dot {
            return (Class::Name, end);
        }
        let class = self.reserved(src, word, end);
        if class == Class::Name && matches!(next, b'"' | b'`') {
            return match macro_text_end(src, end) {
                Some(end) if word == b"var" => (Class::Name, end),
                Some(end) => (Class::Text, end),
                None => (Class::Broken, src.len()),
            };
        }
        (class, end)
    }

    /// What a word is where it stands.
    fn reserved(&mut self, src: &[u8], word: &[u8], end: usize) -> Class {
        let operand = self.operand;
        let bracket = matches!(self.top().scope, Scope::Bracket(_));
        if self.top().names && !(operand && word == b"end") {
            return if operand && word == b"as" { Class::Keyword } else { Class::Name };
        }
        match word {
            b"true" | b"false" | b"nothing" | b"missing" => Class::Constant,
            b"in" | b"isa" if operand => Class::Infix(Level::Compare),
            b"where" if operand => Class::Where,
            b"for" | b"if" if operand && bracket => {
                self.top().macros = false;
                Class::Clause
            }
            b"begin" | b"end" if self.top().index && (word == b"end" || !operand && at(src, end) != b'\n') => Class::Constant,
            b"end" => {
                while self.blocks > 0 && self.frames.pop().is_some_and(|frame| frame.scope != Scope::Block) {}
                self.blocks = self.blocks.saturating_sub(1);
                Class::Keyword
            }
            b"else" | b"elseif" | b"catch" | b"finally" => {
                if !bracket {
                    self.settle();
                }
                Class::Keyword
            }
            b"module" | b"baremodule" | b"function" | b"macro" | b"struct" | b"begin" | b"quote" | b"let" | b"for" | b"while"
            | b"if" | b"try" | b"do" => {
                self.push(Scope::Block);
                Class::Keyword
            }
            b"abstract" | b"primitive" if next_word(src, end) == b"type" => {
                self.push(Scope::Block);
                Class::Keyword
            }
            // `typegroup` holds types that name each other, and is a name anywhere else.
            b"typegroup" if !operand && !bracket && at(src, blanks_end(src, end)) == b'\n' => {
                self.push(Scope::Block);
                Class::Keyword
            }
            b"type" if self.after == After::Type => Class::Keyword,
            b"mutable" if next_word(src, end) == b"struct" => Class::Keyword,
            b"outer" if self.after == After::For && !matches!(next_word(src, end), b"" | b"in") => Class::Keyword,
            b"public" if !operand && !bracket && !matches!(next_word(src, end), b"" | b"in" | b"isa" | b"where") => {
                self.top().names = true;
                Class::Keyword
            }
            b"import" | b"using" | b"export" => {
                self.top().names = true;
                Class::Keyword
            }
            b"return" | b"break" | b"continue" | b"const" | b"global" | b"local" => Class::Keyword,
            _ => Class::Name,
        }
    }

    fn operator(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let operand = self.operand;
        let rest = &src[start..];
        let names = self.top().names && !operand;
        if names && rest[0] == b'.' {
            return (Class::Dots, start + rest.iter().take_while(|byte| **byte == b'.').count());
        }
        if let Some(length) = spelled(rest).filter(|length| !operand && at(src, start + length) == b')') {
            return (Class::Name, start + length);
        }
        let fixed = match rest {
            [b'.', b'.', b'.', ..] => (if operand { Class::Splat } else { Class::Name }, 3),
            [b'.', b'.', ..] => (if operand { Class::Infix(Level::Colon) } else { Class::Name }, 2),
            [b':', b':', ..] => (Class::Typed, 2),
            [b'-', b'>', ..] => (Class::Lambda, 2),
            [b'$', ..] => (Class::Dollar, 1),
            [b'?', ..] if operand => {
                let macros = self.top().macros;
                self.top().ternaries.push(macros);
                (Class::Question, 1)
            }
            [b':', next, ..] if *next != b'=' || !operand => return self.colon(src, start),
            _ => (Class::Other, 0),
        };
        if fixed.1 > 0 {
            return (fixed.0, start + fixed.1);
        }
        match operator(src, start) {
            Some(found) => (self.infix(src, start, found, names), start + found.length),
            None if rest[0] == b'.' => (Class::Dot, start + 1),
            None if rest[0] == b':' => (Class::Constant, start + 1),
            None => (Class::Other, start + 1),
        }
    }

    /// An operator after a value is infix. Before one it is a prefix, or a name
    /// where it is called or handed on: `+(a, b)`, `map(+, xs)`.
    fn infix(&self, src: &[u8], start: usize, found: Operator, names: bool) -> Class {
        match found.infix {
            Some(level) if self.operand => return Class::Infix(level),
            _ if names || !found.prefix => return Class::Name,
            _ => {}
        }
        let next = start + found.length;
        match at(src, blanks_end(src, next)) {
            0 | b')' | b']' | b'}' | b',' | b';' | b'\n' => Class::Name,
            _ if at(src, next) == b'(' || next_word(src, next) == b"end" => Class::Name,
            _ => Class::Prefix,
        }
    }

    fn colon(&mut self, src: &[u8], start: usize) -> (Class, usize) {
        let next = start + 1;
        if self.operand {
            let top = self.top();
            return match top.ternaries.pop() {
                Some(macros) => {
                    top.macros = macros;
                    (Class::Otherwise, next)
                }
                None => (Class::Infix(Level::Colon), next),
            };
        }
        if starts_word(src, next) {
            let end = word_end(src, next);
            let quoted = &src[next..end] == b"var" && at(src, end) == b'"';
            return (Class::Symbol, if quoted { macro_text_end(src, end).unwrap_or(end) } else { end });
        }
        if self.top().names || (self.top().scope == Scope::Bracket(Bracket::Group) && at(src, blanks_end(src, next)) == b')') {
            return (Class::Name, next);
        }
        match at(src, next) {
            b'(' | b'[' | b'{' | b'"' | b'`' | b'\'' | b'@' | b'0'..=b'9' => return (Class::Quote, next),
            b'$' if starts_word(src, next + 1) || matches!(at(src, next + 1), b'(' | b'$') => return (Class::Quote, next),
            _ => {}
        }
        let length = operator(src, next).map(|found| found.length).or_else(|| spelled(&src[next..]));
        length.map_or((Class::Constant, next), |length| (Class::Symbol, next + length))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(src: &str) -> Vec<(Class, &str)> {
        let mut cutter = Cutter::default();
        let (mut tokens, mut start) = (Vec::new(), 0);
        while start < src.len() {
            let (class, end) = cutter.next(src.as_bytes(), start);
            assert!(end > start && end <= src.len(), "no progress at {start} in {src:?}");
            if !matches!(class, Class::Blank | Class::Comment) {
                tokens.push((class, &src[start..end]));
            }
            start = end;
        }
        tokens
    }

    fn count(src: &str, class: Class) -> usize {
        cut(src).into_iter().filter(|token| token.0 == class).count()
    }

    #[test]
    fn a_space_separates_only_in_arrays_and_macros() {
        assert_eq!(count("[a -b (c) d' 'x']", Class::Space), 4);
        assert_eq!(count("[a - b, a + b]", Class::Space), 0);
        assert_eq!(count("@m a -b f(x) - 1\nc", Class::Argument), 3);
        assert_eq!(count("@m in where\n", Class::Argument), 1);
        assert_eq!(count("f(a) - (b)", Class::Space), 0);
        assert_eq!(count("[x for x in xs if x]", Class::Space), 0);
        assert_eq!(count("[x ? a : b c]", Class::Space), 1);
    }

    #[test]
    fn a_colon_is_read_by_what_is_around_it() {
        use Class::*;
        let classes: Vec<Class> = cut("a ? :b : c[1:end]").into_iter().map(|token| token.0).collect();
        assert_eq!(classes, [
            Name, Question, Symbol, Otherwise, Name, Open(Bracket::Index), Number, Infix(Level::Colon), Constant,
            Close(Bracket::Index),
        ]);
        assert_eq!(count("x[:, 1]; f(:)", Constant), 2);
        assert_eq!(count(":(a + b); :$x", Quote), 2);
        assert_eq!(count("Base.:+; :end; :<:; :->; :..; f(:$)", Symbol), 6);
    }

    #[test]
    fn an_end_closes_a_block_or_counts() {
        assert_eq!(count("x[f(end)]\nif a\n b[end] end", Class::Constant), 2);
        assert_eq!(count("x[if a b else c end]", Class::Keyword), 3);
        assert_eq!(count("function f(a\n b end", Class::Keyword), 2);
    }

    #[test]
    fn a_newline_ends_what_is_complete() {
        assert_eq!(count("a +\nb\n\nc", Class::Newline), 1);
        assert_eq!(count("f(a,\nb\n)\n", Class::Newline), 1);
        assert_eq!(count("return\nx\n", Class::Newline), 2);
        assert_eq!(count("x ? a\n : b\n", Class::Newline), 1);
        assert_eq!(count("[a\n b\n]", Class::Newline), 1);
        assert_eq!(count("import A:\n b,\n c\nd", Class::Newline), 1);
    }

    #[test]
    fn strings_hand_out_the_code_in_them() {
        let classes: Vec<&str> = cut(r#""a $b $(f("c")) \$d" r"\d$"i 'x' x'"#).into_iter().map(|token| token.1).collect();
        assert_eq!(classes, [
            "\"", "a ", "$b", " ", "$(", "f", "(", "\"c\"", ")", ")", " \\$d", "\"", "r\"\\d$\"i", "'x'", "x", "'",
        ]);
        assert_eq!(cut("\"\"\"a \"b\" \"\"\"").len(), 1);
        assert_eq!(cut("\"a\nb"), [(Class::Broken, "\"a\nb")]);
    }

    #[test]
    fn an_operator_can_be_a_name() {
        assert_eq!(count("map(+, xs); ==(a, b); (:); (->); f(-)", Class::Name), 10);
        assert_eq!(count("-x; !y; a -b", Class::Prefix), 2);
        assert_eq!(count("2x + 3(y) - 1.5", Class::Coefficient), 2);
    }
}
