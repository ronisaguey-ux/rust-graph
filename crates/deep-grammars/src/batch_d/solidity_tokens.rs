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
}
