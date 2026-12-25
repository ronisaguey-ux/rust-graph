//! Where each Solidity token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Solidity token is depends on what stands around it: `A b;` declares
//! `b`, `A.b;` does not, `{` opens statements, the members of a contract, the
//! options of a call or its named arguments, and in an `assembly` block all
//! words are those of Yul. The cutter has the whole file with its brackets
//! paired, so it looks at what follows and decides each of these once. Neither
//! reader has to, and both cut a file at the same places.
//!
//! What names nothing that runs is one token: a `pragma`, an `import`, a
//! `using`, a type with all its parts, `type(A)`, `override(A, B)`.

use super::solidity_scan::{level, next, pairs, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    Pragma,
    Import,
    Using,
    Name,
    /// The `a` of `{a: b}`.
    Key,
    /// A number with its unit, a basic type, a jump: names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    Keyword,
    /// `public`, `memory`, `unchecked`, `assembly ("memory-safe")`, `let`:
    /// what stands before or after a declaration or before a block.
    Attribute,
    /// Before the name it declares, also where that is left out.
    Type,
    Declared,
    /// The name of a function or a modifier.
    Routine,
    Open(Bracket),
    Close(Bracket),
    /// Also the `:` of `a[b:c]`.
    Comma,
    Semicolon,
    /// Between a key and its value.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    /// `->`
    Arrow,
    Assign,
    Infix(Level),
    /// An operator before a value, also `new`, `emit` and the `add` of Yul.
    Prefix,
    Postfix,
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    Params,
    /// What an `if`, a `while` or a `for` tests.
    Head,
    Array,
    Index,
    Block,
    /// The body of a contract or a `struct`.
    Members,
    /// The names in an `enum`.
    Items,
    /// `f{value: a}`
    Options,
    /// `f({a: b})`
    Fields,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What the statement being read has begun with.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Plain,
    /// After the name of a function, before its body.
    Signature,
    /// After `contract` and its like: what its `{` opens.
    Header(Bracket),
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement or an item begins here.
    start: bool,
    mode: Mode,
    /// What is read is Yul.
    yul: bool,
    /// The names that follow are declared: `let a, b`, `-> a, b`.
    declares: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The name that is declared.
    name: Option<usize>,
}

impl Frame {
    fn new(bracket: Bracket, open: usize, yul: bool) -> Frame {
        let declares = yul && bracket == Bracket::Params;
        Frame { bracket, open, start: true, mode: Mode::Plain, yul, declares, choices: 0, name: None }
    }

    /// The next statement begins.
    fn begin(&mut self) {
        (self.start, self.mode, self.declares, self.choices, self.name) = (true, Mode::Plain, false, 0, None);
    }
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// What the next `(` opens, if a word has decided that.
    head: Option<Bracket>,
    /// The next `{` opens Yul.
    assembly: bool,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let (mut code, mut gaps, mut start) = (Vec::new(), Vec::new(), 0);
    while start < src.len() {
        let token = next(src, start);
        start = token.end;
        if matches!(token.sort, Sort::Blank | Sort::Comment) { gaps.push(token) } else { code.push(token) }
    }
    let mates = pairs(src, &code);
    let frames = vec![Frame::new(Bracket::Block, usize::MAX, false)];
    let mut cutter = Cutter { src, code, mates, frames, last: Class::Semicolon, operand: false, head: None, assembly: false };
    let (mut index, mut all, mut gaps) = (0, Vec::new(), gaps.into_iter().peekable());
    while index < cutter.code.len() {
        let (class, count) = cutter.class(index);
        cutter.follow(class, index);
        let (start, end) = (cutter.code[index].start, cutter.code[index + count - 1].end);
        while let Some(gap) = gaps.next_if(|gap| gap.start < end) {
            // A comment in `mapping(A /* a */ => B)` is part of that token.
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

/// `uint256`, `bytes32`, `fixed128x18`
fn is_basic(word: &[u8]) -> bool {
    let sized = |name: &[u8]| {
        word.strip_prefix(name).is_some_and(|size| size.iter().all(|byte| byte.is_ascii_digit() || *byte == b'x') && !size.starts_with(b"x"))
    };
    matches!(word, b"address" | b"bool" | b"string" | b"byte" | b"var")
        || [&b"uint"[..], b"int", b"bytes", b"fixed", b"ufixed"].iter().any(|name| sized(name))
}

fn is_unit(word: &[u8]) -> bool {
    matches!(
        word,
        b"wei" | b"gwei" | b"szabo" | b"finney" | b"ether" | b"seconds" | b"minutes" | b"hours" | b"days" | b"weeks" | b"years"
    )
}

fn is_attribute(word: &[u8]) -> bool {
    matches!(
        word,
        b"public" | b"private" | b"internal" | b"external" | b"pure" | b"view" | b"payable" | b"constant" | b"immutable" | b"virtual"
            | b"override" | b"anonymous" | b"indexed" | b"memory" | b"storage" | b"calldata" | b"transient"
    )
}

/// The words a declaration begins with that stands in a file or a contract.
fn is_declaration(word: &[u8]) -> bool {
    matches!(
        word,
        b"pragma" | b"import" | b"using" | b"abstract" | b"contract" | b"interface" | b"library" | b"struct" | b"enum" | b"event"
            | b"function" | b"modifier" | b"constructor"
    )
}

/// The words that are no names.
fn is_reserved(word: &[u8]) -> bool {
    is_basic(word)
        || is_declaration(word)
        || is_attribute(word) && word != b"transient"
        || matches!(
            word,
            b"if" | b"else" | b"for" | b"while" | b"do" | b"try" | b"catch" | b"return" | b"returns" | b"break" | b"continue" | b"throw"
                | b"emit" | b"new" | b"delete" | b"is" | b"mapping" | b"assembly" | b"unchecked" | b"true" | b"false"
        )
}

/// The functions of Yul that stand for the operators it does not have.
fn is_operator(word: &[u8]) -> bool {
    matches!(
        word,
        b"add" | b"sub" | b"mul" | b"div" | b"sdiv" | b"mod" | b"smod" | b"exp" | b"addmod" | b"mulmod" | b"signextend" | b"not" | b"lt"
            | b"gt" | b"slt" | b"sgt" | b"eq" | b"iszero" | b"and" | b"or" | b"xor" | b"byte" | b"shl" | b"shr" | b"sar" | b"clz"
    )
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn top(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("the file has a frame")
    }

    fn is_word(&self, index: usize) -> bool {
        self.code.get(index).is_some_and(|token| token.sort == Sort::Word)
    }

    fn is_name(&self, index: usize) -> bool {
        self.is_word(index) && !is_reserved(self.text(index))
    }

    /// The index after the token at `index`, or after the bracket it opens.
    fn past(&self, index: usize) -> usize {
        (self.mates[index].max(index) + 1).min(self.code.len())
    }

    /// The index after `index`, and after the brackets that follow it.
    fn enclosed(&self, index: usize) -> usize {
        if self.text(index + 1) == b"(" { self.past(index + 1) } else { index + 1 }
    }

    /// The index after a `pragma`, an `import` or a `using`, at its `;`. One
    /// that has none ends where the next declaration begins.
    fn directive_end(&self, index: usize) -> usize {
        let mut end = index + 1;
        while end < self.code.len() && !matches!(self.text(end), b";" | b"}") && !is_declaration(self.text(end)) {
            end = self.past(end);
        }
        end
    }

    /// The index after the type that begins at `index`.
    fn type_end(&self, index: usize) -> Option<usize> {
        let word = self.text(index);
        let mut end = match word {
            b"mapping" => self.enclosed(index),
            b"function" => {
                let mut end = self.enclosed(index);
                while is_attribute(self.text(end)) && !matches!(self.text(end), b"memory" | b"storage" | b"calldata") {
                    end += 1;
                }
                if self.text(end) == b"returns" { self.enclosed(end) } else { end }
            }
            b"address" if self.text(index + 1) == b"payable" => index + 2,
            _ if is_basic(word) => index + 1,
            _ if !self.is_name(index) => return None,
            _ => {
                let mut end = index + 1;
                while self.text(end) == b"." && self.is_word(end + 1) {
                    end += 2;
                }
                end
            }
        };
        while self.text(end) == b"[" && self.mates[end] != end {
            end = self.past(end);
        }
        Some(end)
    }

    /// The index of the name that is declared after a type, behind what stands
    /// between them.
    fn declared(&self, mut index: usize) -> Option<usize> {
        while is_attribute(self.text(index)) && (self.text(index) != b"transient" || self.is_word(index + 1)) {
            index = self.enclosed(index);
        }
        self.is_name(index).then_some(index)
    }

    /// The type at `index`, if it is one.
    fn typed(&mut self, index: usize) -> Option<(Class, usize)> {
        let end = self.type_end(index)?;
        let name = self.declared(end);
        if self.top().bracket != Bracket::Params {
            let after = self.text(name? + 1);
            if !matches!(after, b"" | b";" | b"=" | b"," | b")") {
                return None;
            }
        }
        self.top().name = name;
        Some((Class::Type, end - index))
    }

    /// What the tokens from `index` on are, and how many of them are one.
    fn class(&mut self, index: usize) -> (Class, usize) {
        let (start, yul) = (std::mem::take(&mut self.top().start), self.top().yul);
        match self.code[index].sort {
            Sort::Number => (Class::Constant, 1 + usize::from(is_unit(self.text(index + 1)))),
            Sort::Text => (Class::Text, 1),
            Sort::Broken => (Class::Broken, 1),
            Sort::Word if self.last == Class::Dot => (Class::Name, 1),
            Sort::Word if yul => (self.yul(index), 1),
            Sort::Word => self.word(index, start),
            Sort::Operator => (self.operator(index), 1),
            _ => (Class::Other, 1),
        }
    }

    fn yul(&mut self, index: usize) -> Class {
        let names = matches!(self.last, Class::Attribute | Class::Arrow | Class::Comma | Class::Open(_));
        match self.text(index) {
            b"let" => Class::Attribute,
            b"if" | b"for" | b"switch" | b"case" | b"default" => Class::Keyword,
            b"function" => {
                self.head = Some(Bracket::Params);
                Class::Keyword
            }
            b"break" | b"continue" | b"leave" | b"true" | b"false" => Class::Constant,
            _ if self.top().declares && names => Class::Declared,
            _ if self.last == Class::Keyword && self.text(index - 1) == b"function" => Class::Routine,
            word if is_operator(word) && self.text(index + 1) == b"(" => Class::Prefix,
            _ => Class::Name,
        }
    }

    fn word(&mut self, index: usize, start: bool) -> (Class, usize) {
        let (word, after) = (self.text(index), self.text(index + 1));
        let (bracket, mode, name) = (self.top().bracket, self.top().mode, self.top().name);
        let follows = |keyword: &[u8]| self.last == Class::Keyword && self.text(index - 1) == keyword;
        if name == Some(index) {
            return (Class::Declared, 1);
        }
        if follows(b"function") || follows(b"modifier") {
            return (Class::Routine, 1);
        }
        if follows(b"catch") || bracket == Bracket::Items {
            return (if bracket == Bracket::Items { Class::Constant } else { Class::Attribute }, 1);
        }
        if is_attribute(word) && !(word == b"payable" && after == b"(") {
            // `transient` alone is a name.
            if mode == Mode::Signature || name.is_some() || bracket == Bracket::Params || word != b"transient" {
                let end = if word == b"override" { self.enclosed(index) } else { index + 1 };
                return (Class::Attribute, end - index);
            }
        }
        if start && matches!(bracket, Bracket::Options | Bracket::Fields) && after == b":" {
            return (Class::Key, 1);
        }
        if start && matches!(bracket, Bracket::Block | Bracket::Members) {
            if let Some(found) = self.statement(index) {
                return found;
            }
        }
        if start && !matches!(bracket, Bracket::Call | Bracket::Index | Bracket::Array | Bracket::Options | Bracket::Fields) {
            if let Some(found) = self.typed(index) {
                return found;
            }
        }
        match word {
            b"contract" | b"interface" | b"library" | b"struct" | b"enum" | b"event" => {
                self.top().name = Some(index + 1);
                self.top().mode = match word {
                    b"enum" => Mode::Header(Bracket::Items),
                    b"event" => Mode::Signature,
                    _ => Mode::Header(Bracket::Members),
                };
                self.head = Some(Bracket::Params).filter(|_| word == b"event");
                (Class::Keyword, 1)
            }
            b"function" | b"modifier" => {
                (self.top().mode, self.head) = (Mode::Signature, Some(Bracket::Params));
                (Class::Keyword, 1)
            }
            b"if" | b"while" | b"for" => {
                self.head = Some(Bracket::Head);
                (Class::Keyword, 1)
            }
            b"catch" | b"returns" => {
                self.head = Some(Bracket::Params);
                (Class::Keyword, 1)
            }
            b"else" | b"do" | b"try" | b"return" | b"is" => (Class::Keyword, 1),
            b"abstract" => (Class::Attribute, 1),
            b"layout" if after == b"at" && matches!(mode, Mode::Header(_)) => {
                let mut end = index + 1;
                while end < self.code.len() && !matches!(self.text(end), b"is" | b"{" | b"}") {
                    end = self.past(end);
                }
                (Class::Attribute, end - index)
            }
            b"new" | b"delete" => (Class::Prefix, 1),
            b"emit" if self.is_word(index + 1) => (Class::Prefix, 1),
            b"break" | b"continue" | b"throw" | b"true" | b"false" => (Class::Constant, 1),
            b"type" | b"mapping" if after == b"(" => (Class::Constant, self.enclosed(index) - index),
            b"payable" => (Class::Constant, 1),
            b"address" if after == b"payable" => (Class::Constant, 2),
            _ if is_basic(word) => {
                // `new uint256[](a)` makes no call.
                let end = if self.text(index.wrapping_sub(1)) == b"new" { self.type_end(index) } else { None };
                (Class::Constant, end.map_or(1, |end| end - index))
            }
            _ if self.last == Class::Prefix && self.text(index - 1) == b"new" => match self.type_end(index) {
                Some(end) if self.text(end - 1) == b"]" => (Class::Constant, end - index),
                _ => (Class::Name, 1),
            },
            _ => (Class::Name, 1),
        }
    }

    /// The words only a statement begins with, some of which are names
    /// elsewhere.
    fn statement(&mut self, index: usize) -> Option<(Class, usize)> {
        let after = self.text(index + 1);
        Some(match self.text(index) {
            b"pragma" => (Class::Pragma, self.directive_end(index) - index),
            b"import" => (Class::Import, self.directive_end(index) - index),
            b"using" => (Class::Using, self.directive_end(index) - index),
            b"constructor" | b"fallback" | b"receive" if after == b"(" && self.top().bracket == Bracket::Members => {
                (self.top().mode, self.head) = (Mode::Signature, Some(Bracket::Params));
                (Class::Routine, 1)
            }
            b"error" if self.is_word(index + 1) && self.text(index + 2) == b"(" => {
                (self.top().mode, self.top().name, self.head) = (Mode::Signature, Some(index + 1), Some(Bracket::Params));
                (Class::Keyword, 1)
            }
            b"type" if self.text(index + 2) == b"is" => {
                self.top().name = Some(index + 1);
                (Class::Keyword, 1)
            }
            b"revert" if self.is_word(index + 1) => (Class::Prefix, 1),
            b"unchecked" => (Class::Attribute, 1),
            b"var" if after == b"(" => (Class::Attribute, 1),
            b"assembly" => {
                let mut end = index + 1;
                while end < self.code.len() && (self.code[end].sort == Sort::Text || self.text(end) == b"(") {
                    end = self.past(end);
                }
                self.assembly = true;
                (Class::Attribute, end - index)
            }
            b"_" if after == b";" => (Class::Constant, 1),
            _ => return None,
        })
    }

    fn operator(&mut self, index: usize) -> Class {
        let op = self.text(index);
        match op {
            b"(" | b"[" if self.mates[index] == index => Class::Other,
            b"(" | b"[" | b"{" => self.open(index),
            b")" | b"]" | b"}" => self.close(index),
            b"," => Class::Comma,
            b";" => Class::Semicolon,
            b"." => Class::Dot,
            b"->" => Class::Arrow,
            b"?" => Class::Choice,
            b":" if self.last == Class::Key => Class::Pair,
            b":" if self.top().choices > 0 => Class::Otherwise,
            b":" if self.top().bracket == Bracket::Index => Class::Comma,
            b"++" | b"--" => if self.operand { Class::Postfix } else { Class::Prefix },
            b"!" | b"~" => Class::Prefix,
            b"-" | b"+" if !self.operand => Class::Prefix,
            b"=" | b":=" => Class::Assign,
            _ => match level(op) {
                Some(level) => Class::Infix(level),
                None if op.len() > 1 && op.ends_with(b"=") => Class::Assign,
                None => Class::Other,
            },
        }
    }

    fn open(&mut self, index: usize) -> Class {
        let (head, assembly) = (self.head.take(), self.text(index) == b"{" && std::mem::take(&mut self.assembly));
        let (around, mode, yul) = (self.top().bracket, self.top().mode, self.top().yul);
        let empty = self.mates[index] == index + 1;
        let bracket = match self.text(index) {
            b"(" => match head {
                Some(head) => head,
                None if self.operand => Bracket::Call,
                None => Bracket::Group,
            },
            b"[" if self.operand => Bracket::Index,
            b"[" => Bracket::Array,
            _ if yul || assembly => Bracket::Block,
            _ => match mode {
                Mode::Header(bracket) => bracket,
                Mode::Signature => Bracket::Block,
                Mode::Plain if matches!(around, Bracket::Call | Bracket::Group) && !self.operand => Bracket::Fields,
                Mode::Plain if self.operand && (self.text(index + 2) == b":" || empty && self.text(index + 2) == b"(") => {
                    Bracket::Options
                }
                Mode::Plain => Bracket::Block,
            },
        };
        self.frames.push(Frame::new(bracket, index, yul || assembly));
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
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Declared | Class::Postfix => true,
            Class::Close(bracket) => {
                matches!(bracket, Bracket::Group | Bracket::Call | Bracket::Array | Bracket::Index | Bracket::Options | Bracket::Fields)
            }
            Class::Attribute => self.operand,
            _ => false,
        };
        self.last = class;
        let word = self.text(index);
        let top = self.frames.last_mut().expect("the file has a frame");
        top.declares &= matches!(class, Class::Declared | Class::Comma | Class::Open(_));
        match class {
            Class::Attribute if top.yul => top.declares = true,
            Class::Arrow => top.declares = true,
            Class::Choice => top.choices += 1,
            Class::Otherwise => top.choices -= 1,
            Class::Keyword if matches!(word, b"else" | b"do") => top.start = true,
            Class::Close(Bracket::Head) => top.start = true,
            Class::Semicolon | Class::Close(Bracket::Block | Bracket::Members | Bracket::Items) => {
                top.begin();
                (self.head, self.assembly) = (None, false);
            }
            Class::Comma => (top.start, top.name, top.choices) = (true, None, 0),
            _ => {}
        }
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
        let src = "import {A, /* b */ B} from \"c\"; contract C is A(1) { mapping(A /* d */ => B) e; } } ( [ {";
        let tokens = cut(src.as_bytes());
        assert_eq!(tokens.first().map(|token| token.start), Some(0));
        assert_eq!(tokens.last().map(|token| token.end), Some(src.len()));
        assert!(tokens.windows(2).all(|pair| pair[0].end == pair[1].start));
    }

    #[test]
    fn a_name_after_a_type_is_declared() {
        let src = "function f(A.B[2] memory a, address payable) { uint b = c; A d; (A e, , f) = g; h.i; j[1] = k; revert L(m); emit N(o); }";
        assert_eq!(only(src, &[Class::Declared]), ["a", "b", "d", "e"]);
        assert_eq!(only(src, &[Class::Type]), ["A.B[2]", "address payable", "uint", "A", "A"]);
    }

    #[test]
    fn words_are_names_where_they_begin_nothing() {
        let src = "contract A { error B(uint a); uint transient; uint transient c; function f(address from, uint error) { error = type(uint).max; } }";
        assert_eq!(only(src, &[Class::Declared]), ["A", "B", "a", "transient", "c", "from", "error"]);
        assert_eq!(only(src, &[Class::Name]), ["error", "max"]);
        assert_eq!(only("type A is uint; type(B).c;", &[Class::Declared, Class::Name]), ["A", "c"]);
    }

    #[test]
    fn a_function_type_is_one_token() {
        let src = "contract A { function(uint) external returns (uint) f; function () external payable { } function g() h { } }";
        assert_eq!(only(src, &[Class::Type]), ["function(uint) external returns (uint)"]);
        assert_eq!(only(src, &[Class::Routine, Class::Name]), ["g", "h"]);
    }

    #[test]
    fn a_brace_opens_what_stands_before_it() {
        assert_eq!(opened("a.b{value: 1}(c); f({a: 1}); f{}();"), "Options Call Call Fields Options Call");
        assert_eq!(opened("contract A { struct B { uint a; } enum C { D } }"), "Members Members Items");
        assert_eq!(opened("try a.b(1) returns (uint c) { } catch Error(string memory d) { } catch { }"), "Call Params Block Params Block Block");
        assert_eq!(only("a[b ? c : d:e]", &[Class::Otherwise, Class::Comma]), [":", ":"]);
        assert_eq!(opened("if (a) { } for (;;) { } while (b) { } (c);"), "Head Block Head Block Head Block Group");
    }

    #[test]
    fn the_words_of_an_assembly_block_are_those_of_yul() {
        let src = "assembly (\"memory-safe\") { let a, b := f(add(c, 1)) function g(d, e) -> h, i { h := d leave } return(a, b) } return a;";
        assert_eq!(only(src, &[Class::Declared]), ["a", "b", "d", "e", "h", "i"]);
        assert_eq!(only(src, &[Class::Attribute, Class::Prefix, Class::Routine]), ["assembly (\"memory-safe\")", "let", "add", "g"]);
        assert_eq!(only(src, &[Class::Keyword]), ["function", "return"]);
    }

    #[test]
    fn a_directive_without_an_end_stops_at_the_next_declaration() {
        let src = "import \"a\" contract A { using B for C } pragma solidity ^0.8.0; using {d as +} for E global;";
        assert_eq!(only(src, &[Class::Import, Class::Using, Class::Pragma]), [
            "import \"a\"",
            "using B for C",
            "pragma solidity ^0.8.0",
            "using {d as +} for E global",
        ]);
    }
}
