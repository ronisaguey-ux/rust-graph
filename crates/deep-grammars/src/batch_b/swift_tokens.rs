//! Where each Swift token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a Swift token is depends on what stands around it: a line ends a
//! statement or goes on in the next, `{` opens statements, a type, accessors or
//! a closure, `a:` names an argument or a parameter, and most of the words that
//! begin a declaration are names elsewhere. The cutter has the whole file with
//! its brackets paired, so it looks at what follows and decides each of these
//! once. Neither reader has to, and both cut a file at the same places.
//!
//! What names nothing that runs is one token: a type with its arguments, `: T`,
//! `-> T`, `as T`, the bounds of a generic, an import, a `typealias`.

use super::swift_scan::{level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// A `;`, or the end of a line that ends a statement.
    End,
    /// Also `#name`.
    Name,
    /// A number, `nil`, `_`, a type as a value, a jump: names nothing.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    Keyword,
    /// An `if`, a `switch` or a `do` that is a value.
    Inline,
    Import,
    /// `typealias`, `associatedtype`, `operator`, `precedencegroup`.
    Alias,
    /// `static`, `private(set)`, the `let` of a pattern, `async throws`.
    Modifier,
    /// `@A.b`, and `@objc(a)`, whose arguments are no values.
    Attribute,
    /// `a:` before an argument or a closure after a call.
    Label,
    /// What a type extends, and what a case of an `enum` holds.
    Type,
    /// `: T`
    Kind,
    /// `-> T`
    Result,
    /// `<T: A>` and `where T: A` in a declaration.
    Bounds,
    /// The name of a variable, a parameter or a type.
    Declared,
    /// The name of a function, an operator, `init`, `subscript`.
    Routine,
    /// A case of an `enum`.
    Item,
    /// `get`, `didSet`
    Accessor,
    /// `.a` without anything before the dot.
    Implicit,
    /// `\A.b`
    KeyPath,
    /// `#selector(a.b(_:))`
    Selector,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// After a `case`, and before what a type extends.
    Colon,
    /// Between a key and its value.
    Pair,
    Choice,
    /// The `:` of `a ? b : c`.
    Otherwise,
    /// The `in` of a `for` and of a closure.
    In,
    Where,
    Assign,
    Infix(Level),
    /// An operator before a value, also `try` and `await`.
    Prefix,
    /// `a!`, `as T`, `is T`, `f<T>`, `f(_:)`
    Postfix,
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    Call,
    /// The arguments of an attribute.
    Given,
    List,
    Index,
    /// The parameters of a function or a closure, and what an `enum` case holds.
    Params,
    Block,
    /// The body of a type.
    Members,
    /// The body of a variable that has `get`, `didSet` or the like.
    Accessors,
    Closure,
    /// A closure that names what it captures or takes.
    Taking,
    Captures,
    /// `\(a)`
    Code,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What the statement being read has begun with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Plain,
    /// After the name of a function or an accessor, before its body.
    Signature,
    /// After `class` and its like, before the body.
    Header,
    /// After `if` and its like, before the block.
    Head,
    /// After `guard`, before `else`: any `{` is a closure.
    Guard,
    /// After `let` and `var`.
    Binding,
    /// The cases of an `enum`.
    Items,
    /// The `case` of a `switch`.
    Case,
}

struct Frame {
    bracket: Bracket,
    /// The index of the token that opened it.
    open: usize,
    /// A statement, a parameter or an argument begins here.
    start: bool,
    mode: Mode,
    /// A name that stands alone is declared: after `let`, or in `for a in b`.
    binds: bool,
    /// What `binds` is again after a comma.
    rebinds: bool,
    /// The variable being declared has got its value.
    valued: bool,
    /// The body of an `enum`.
    items: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
    /// The `in` of a closure.
    turn: Option<usize>,
}

impl Frame {
    fn new(bracket: Bracket, open: usize) -> Frame {
        Frame {
            bracket,
            open,
            start: true,
            mode: Mode::Plain,
            binds: false,
            rebinds: false,
            valued: false,
            items: false,
            choices: 0,
            turn: None,
        }
    }

    /// The next statement begins.
    fn begin(&mut self) {
        (self.start, self.mode, self.choices) = (true, Mode::Plain, 0);
        (self.binds, self.valued) = (false, false);
    }

    fn holds_statements(&self) -> bool {
        self.turn.is_none()
            && matches!(self.bracket, Bracket::Block | Bracket::Members | Bracket::Accessors | Bracket::Closure | Bracket::Taking)
    }
}

struct Cutter<'a> {
    src: &'a [u8],
    /// The tokens that are neither blank nor comments.
    code: Vec<Raw>,
    /// The bracket each bracket belongs to.
    mates: Vec<usize>,
    /// True for the first token of a line.
    fresh: Vec<bool>,
    /// True for a word that stands before a declaration.
    modifies: Vec<bool>,
    frames: Vec<Frame>,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    operand: bool,
    /// A line that ends here ends the statement.
    done: bool,
    /// The `while` after each `repeat { ... }`.
    untils: Vec<usize>,
    /// The next token names what is declared.
    names: Option<Class>,
    /// The next bracket opens the body of a type, and of an `enum` or not.
    items: bool,
    found: Vec<Token>,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let (mut code, mut gaps, mut fresh, mut line) = (Vec::new(), Vec::new(), Vec::new(), true);
    for token in scan(src) {
        if matches!(token.sort, Sort::Blank | Sort::Comment) {
            line |= token.sort == Sort::Blank && src[token.start..token.end].contains(&b'\n');
            gaps.push(token);
        } else {
            code.push(token);
            fresh.push(std::mem::take(&mut line));
        }
    }
    let mates = pairs(src, &code);
    let mut cutter = Cutter {
        src,
        code,
        mates,
        fresh,
        modifies: Vec::new(),
        frames: vec![Frame::new(Bracket::Block, usize::MAX)],
        last: Class::End,
        operand: false,
        done: false,
        untils: Vec::new(),
        names: None,
        items: false,
        found: Vec::new(),
    };
    cutter.modifies = vec![false; cutter.code.len()];
    for index in (0..cutter.code.len()).rev() {
        cutter.modifies[index] = cutter.modifier(index);
    }
    let (mut index, mut ends) = (0, Vec::new());
    while index < cutter.code.len() {
        if cutter.breaks(index) {
            ends.push(cutter.code[index].start);
            cutter.top().begin();
            (cutter.operand, cutter.done, cutter.names, cutter.last) = (false, false, None, Class::End);
        }
        let (class, count) = cutter.class(index);
        let count = count.clamp(1, cutter.code.len() - index);
        let end = cutter.code[index + count - 1].end;
        cutter.found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index, index + count);
        index += count;
    }
    join(src, cutter.found, gaps, ends)
}

/// The tokens with what stands between them. `ends` are the tokens before which
/// a line ends the statement.
fn join(src: &[u8], found: Vec<Token>, gaps: Vec<Raw>, ends: Vec<usize>) -> Vec<Token> {
    let (mut all, mut gaps, mut ends) = (Vec::new(), gaps.into_iter().peekable(), ends.into_iter().peekable());
    for token in found {
        let mut ended = ends.next_if_eq(&token.start).is_none();
        while let Some(gap) = gaps.next_if(|gap| gap.start < token.end) {
            // A comment in `[A, /* b */ B]` is part of that token.
            if gap.start < token.start {
                let class = match gap.sort {
                    Sort::Comment => Class::Comment,
                    _ if !ended && src[gap.start..gap.end].contains(&b'\n') => Class::End,
                    _ => Class::Blank,
                };
                ended |= class == Class::End;
                all.push(Token { class, start: gap.start, end: gap.end });
            }
        }
        all.push(token);
    }
    all.extend(gaps.map(|gap| {
        let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
        Token { class, start: gap.start, end: gap.end }
    }));
    all
}

/// The words before a declaration.
fn is_modifier(word: &[u8]) -> bool {
    matches!(
        word,
        b"public" | b"private" | b"internal" | b"fileprivate" | b"open" | b"package" | b"static" | b"class" | b"final" | b"override"
            | b"mutating" | b"nonmutating" | b"lazy" | b"weak" | b"unowned" | b"required" | b"convenience" | b"optional" | b"dynamic"
            | b"indirect" | b"prefix" | b"postfix" | b"infix" | b"nonisolated" | b"isolated" | b"distributed" | b"async" | b"borrowing"
            | b"consuming" | b"__consuming" | b"_const" | b"_local"
    )
}

/// The words a declaration begins with.
fn is_declaration(word: &[u8]) -> bool {
    matches!(
        word,
        b"let" | b"var" | b"func" | b"class" | b"struct" | b"enum" | b"protocol" | b"extension" | b"init" | b"deinit" | b"subscript"
            | b"typealias" | b"associatedtype" | b"operator" | b"precedencegroup" | b"import" | b"case"
    )
}

/// The words of a statement that are never names.
fn is_statement(word: &[u8]) -> bool {
    matches!(
        word,
        b"if" | b"else" | b"guard" | b"while" | b"for" | b"repeat" | b"switch" | b"case" | b"default" | b"do" | b"catch" | b"defer"
            | b"return" | b"throw" | b"break" | b"continue" | b"fallthrough"
    )
}

/// The words that are no names.
fn is_reserved(word: &[u8]) -> bool {
    is_statement(word)
        || matches!(
            word,
            b"let" | b"var" | b"func" | b"struct" | b"enum" | b"protocol" | b"extension" | b"class" | b"import" | b"typealias" | b"in"
                | b"is" | b"as" | b"where" | b"try" | b"throws" | b"rethrows" | b"nil" | b"true" | b"false" | b"inout"
        )
}

/// The words that say what a function does besides its result.
fn is_effect(word: &[u8]) -> bool {
    matches!(word, b"async" | b"throws" | b"rethrows" | b"reasync")
}

/// The words before a type.
fn qualifies(word: &[u8]) -> bool {
    matches!(
        word,
        b"inout" | b"some" | b"any" | b"borrowing" | b"consuming" | b"__owned" | b"__shared" | b"isolated" | b"sending" | b"each"
            | b"repeat" | b"nonisolated" | b"_const"
    )
}

fn is_accessor(word: &[u8]) -> bool {
    matches!(
        word,
        b"get" | b"set" | b"willSet" | b"didSet" | b"_read" | b"_modify" | b"read" | b"modify" | b"init" | b"unsafeAddress"
            | b"unsafeMutableAddress"
    )
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn sort(&self, index: usize) -> Sort {
        self.code.get(index).map_or(Sort::Other, |token| token.sort)
    }

    fn top(&mut self) -> &mut Frame {
        // The frame of the file is never popped.
        self.frames.last_mut().expect("the file has a frame")
    }

    fn is_word(&self, index: usize) -> bool {
        self.sort(index) == Sort::Word
    }

    fn is_name(&self, index: usize) -> bool {
        self.is_word(index) && !is_reserved(self.text(index))
    }

    fn is_fresh(&self, index: usize) -> bool {
        self.fresh.get(index).copied().unwrap_or(true)
    }

    /// The index after the bracket at `index`, or `index` if none opens there.
    fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |mate| if *mate > index { mate + 1 } else { index })
    }

    /// True when the tokens before `index` and at it touch.
    fn touches(&self, index: usize) -> bool {
        index > 0 && self.code.get(index).is_some_and(|token| token.start == self.code[index - 1].end)
    }

    /// The index after the rest of the line.
    fn line_end(&self, index: usize) -> usize {
        let mut end = index + 1;
        while end < self.code.len() && !self.is_fresh(end) && !matches!(self.text(end), b";" | b"}") {
            end += 1;
        }
        end
    }

    /// The index after the attribute at `index`, with its arguments.
    fn attribute_end(&self, index: usize) -> usize {
        let mut end = index + 2;
        while self.text(end) == b"." && self.is_word(end + 1) {
            end += 2;
        }
        end += usize::from(self.sort(end) == Sort::Generics);
        if self.touches(end) { self.past(end) } else { end }
    }

    /// The index after `async throws(E)`, if it stands at `index`.
    fn effects_end(&self, index: usize) -> usize {
        let mut end = index;
        while self.is_word(end) && is_effect(self.text(end)) {
            end = if self.touches(end + 1) { self.past(end + 1) } else { end + 1 };
        }
        end
    }

    /// The index after the type at `index`, if one can stand there.
    fn type_end(&self, index: usize) -> Option<usize> {
        let mut at = index;
        loop {
            let opens = self.is_word(at + 1) || matches!(self.text(at + 1), b"(" | b"[" | b"@" | b"~");
            match self.text(at) {
                b"@" if self.is_word(at + 1) => at = self.attribute_end(at),
                b"~" => at += 1,
                // `nonisolated(nonsending)`
                b"nonisolated" if self.text(at + 1) == b"(" => at = self.past(at + 1),
                word if self.is_word(at) && qualifies(word) && opens && !self.is_fresh(at + 1) => at += 1,
                _ => break,
            }
        }
        let mut end = match self.text(at) {
            b"(" => {
                let end = self.past(at);
                let arrow = self.effects_end(end);
                if self.text(arrow) == b"->" {
                    return self.type_end(arrow + 1);
                }
                end
            }
            b"[" => self.past(at),
            _ if self.is_name(at) => at + 1,
            _ => at,
        };
        if end == at {
            return None;
        }
        loop {
            let (text, next) = (self.text(end), end + 1);
            end = match self.sort(end) {
                Sort::Generics => next,
                Sort::Postfix if matches!(text, b"?" | b"!" | b"...") => next,
                Sort::Mark if text == b"." && self.is_word(next) && !self.is_fresh(end) => next + 1,
                Sort::Infix if text == b"&" => return Some(self.type_end(next).unwrap_or(end)),
                _ => return Some(end),
            };
        }
    }

    /// The index after `T: A, U.B == C`.
    fn bounds_end(&self, index: usize) -> usize {
        let mut end = index;
        while let Some(next) = self.type_end(end) {
            end = match self.text(next) {
                b":" | b"==" => self.type_end(next + 1).unwrap_or(next + 1),
                _ => next,
            };
            if self.text(end) != b"," {
                break;
            }
            end += 1;
        }
        end
    }

    /// True when a value may start at `index`, on the line of what is before.
    fn starts_value(&self, index: usize) -> bool {
        if self.is_fresh(index) {
            return false;
        }
        match self.sort(index) {
            Sort::Word => !matches!(self.text(index), b"in" | b"is" | b"as" | b"where" | b"else"),
            Sort::Number | Sort::Text | Sort::Quote | Sort::Macro | Sort::Prefix | Sort::Broken => true,
            Sort::Mark => matches!(self.text(index), b"(" | b"[" | b"{" | b"." | b"\\"),
            _ => false,
        }
    }

    /// True when what starts at `index` can follow no name.
    fn starts_name(&self, index: usize) -> bool {
        !matches!(self.sort(index), Sort::Mark | Sort::Prefix) || self.text(index) == b"&"
    }

    /// True when the word at `index` stands before a declaration.
    fn modifies(&self, index: usize) -> bool {
        self.modifies.get(index).is_some_and(|modifies| *modifies)
    }

    /// What `modifies` is at `index`, when it is known for all that follows.
    fn modifier(&self, index: usize) -> bool {
        if !self.is_word(index) || !is_modifier(self.text(index)) {
            return false;
        }
        let mut at = index + 1;
        if self.text(at) == b"(" && self.mates[at] == at + 2 {
            at += 3;
        }
        while self.text(at) == b"@" {
            at = self.attribute_end(at);
        }
        let word = self.text(at);
        let accesses = is_accessor(word) && matches!(self.text(at + 1), b"{" | b"(");
        self.is_word(at) && (is_declaration(word) || self.declares_too(at) || accesses) || self.modifies(at)
    }

    /// `actor A {`, `macro a(`: words that are names in any other place.
    fn declares_too(&self, index: usize) -> bool {
        let next = index + 1;
        let named = self.is_name(next) && !self.is_fresh(next);
        let after = self.text(next + 1);
        named
            && match self.text(index) {
                b"actor" => matches!(after, b"{" | b":" | b"where") || self.sort(next + 1) == Sort::Generics,
                b"macro" => after == b"(" || self.sort(next + 1) == Sort::Generics,
                _ => false,
            }
    }

    /// True when the line before `index` ends a statement.
    fn breaks(&mut self, index: usize) -> bool {
        if !self.fresh[index] || !(self.operand || self.done) || !self.top().holds_statements() {
            return false;
        }
        let (mode, choices) = (self.top().mode, self.top().choices);
        if matches!(mode, Mode::Head | Mode::Guard | Mode::Header | Mode::Case) {
            return false;
        }
        let word = self.text(index);
        !match self.sort(index) {
            Sort::Word => match word {
                b"else" | b"catch" | b"as" | b"is" | b"in" => true,
                b"where" => mode == Mode::Signature,
                b"while" => self.untils.last() == Some(&index),
                _ if is_effect(word) => mode == Mode::Signature && !self.modifies(index),
                _ => self.closes_with(index),
            },
            Sort::Mark => match word {
                b"{" => self.operand || mode == Mode::Signature,
                b"(" | b"[" | b"@" | b"\\" => false,
                b":" => choices > 0 || self.top().binds,
                _ => true,
            },
            Sort::Infix | Sort::Postfix | Sort::CodeEnd | Sort::Piece | Sort::Unquote => true,
            _ => false,
        }
    }

    /// `} label: {`: another closure of the same call.
    fn closes_with(&self, index: usize) -> bool {
        matches!(self.last, Class::Close(Bracket::Closure | Bracket::Taking))
            && self.is_word(index)
            && self.text(index + 1) == b":"
            && self.text(index + 2) == b"{"
    }

    /// What the token at `index` is, and how many it takes together.
    fn class(&mut self, index: usize) -> (Class, usize) {
        if let Some(class) = self.names.take() {
            if let Some(count) = self.named(index, class) {
                return (class, count);
            }
        }
        let paired = self.mates[index] != index;
        match self.sort(index) {
            Sort::Word if self.last == Class::Dot => (Class::Name, 1),
            Sort::Word => self.word(index),
            Sort::Mark => self.mark(index),
            sort => {
                let begins = std::mem::replace(&mut self.top().start, false);
                match sort {
                    Sort::Macro => self.macro_name(index),
                    Sort::Number => (Class::Constant, 1),
                    Sort::Text => (Class::Text, 1),
                    Sort::Quote if paired => (Class::Quote, 1),
                    Sort::Unquote if paired => (Class::Unquote, 1),
                    Sort::Piece => (Class::Piece, 1),
                    Sort::Code if paired => {
                        self.frames.push(Frame::new(Bracket::Code, index));
                        (Class::Open(Bracket::Code), 1)
                    }
                    Sort::CodeEnd => (self.close(index), 1),
                    Sort::Generics if matches!(self.top().mode, Mode::Signature | Mode::Header) => (Class::Bounds, 1),
                    Sort::Generics => (Class::Postfix, 1),
                    Sort::Infix | Sort::Prefix | Sort::Postfix => {
                        // `~Copyable` in what a type extends.
                        self.top().start = begins;
                        if let Some(end) = self.extended(index) {
                            return (Class::Type, end - index);
                        }
                        self.top().start = false;
                        self.operator(index)
                    }
                    Sort::Other => (Class::Other, 1),
                    _ => (Class::Broken, 1),
                }
            }
        }
    }

    /// How many tokens the name of what is declared takes.
    fn named(&mut self, index: usize, class: Class) -> Option<usize> {
        let count = match class {
            // `extension A.B`
            Class::Declared => self.type_end(index).filter(|_| !self.is_fresh(index) || self.is_name(index))? - index,
            _ => usize::from(self.is_word(index)),
        };
        // The parameters of a type are its bounds.
        let bounded = count > 1 && self.sort(index + count - 1) == Sort::Generics;
        (count > 0).then_some(count - usize::from(bounded))
    }

    /// The end of a type at `index` where only types stand.
    fn extended(&mut self, index: usize) -> Option<usize> {
        let top = self.top();
        let header = top.mode == Mode::Header;
        let held = top.bracket == Bracket::Params && !top.binds && top.start;
        // `protocol A: class`
        if header && self.text(index) == b"class" {
            return Some(index + 1);
        }
        if header || held { self.type_end(index).filter(|end| *end > index) } else { None }
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let (word, after) = (self.text(index), self.text(index + 1));
        let (mode, bracket, turn) = (self.top().mode, self.top().bracket, self.top().turn);
        let begins = self.top().start;
        if turn == Some(index) {
            return (Class::In, 1);
        }
        let labelled = matches!(bracket, Bracket::Call | Bracket::Group | Bracket::Index | Bracket::Given | Bracket::Code);
        if self.closes_with(index) || begins && labelled && after == b":" {
            self.top().start = false;
            return (Class::Label, 2);
        }
        if let Some(found) = self.goes_on(index) {
            return found;
        }
        if begins && self.top().holds_statements() {
            if let Some(found) = self.opening(index) {
                return found;
            }
        }
        if begins && bracket == Bracket::Params {
            if let Some(found) = self.parameter(index) {
                return found;
            }
        }
        if let Some(end) = self.extended(index) {
            self.top().start = false;
            return (Class::Type, end - index);
        }
        self.top().start = false;
        if mode == Mode::Items && !self.operand && !self.top().valued {
            return (Class::Item, 1);
        }
        if mode == Mode::Signature || turn.is_some() || mode == Mode::Head && !self.operand {
            let end = self.effects_end(index);
            if end > index {
                return (Class::Modifier, end - index);
            }
        }
        if bracket == Bracket::Captures && begins {
            if matches!(word, b"weak" | b"unowned") && after != b"=" {
                self.top().start = true;
                let safe = after == b"(";
                return (Class::Modifier, if safe { self.past(index + 1) - index } else { 1 });
            }
            if after == b"=" {
                return (Class::Declared, 1);
            }
        }
        self.value(index)
    }

    /// The words inside a statement that has begun.
    fn goes_on(&mut self, index: usize) -> Option<(Class, usize)> {
        let (word, after) = (self.text(index), self.text(index + 1));
        let (mode, operand) = (self.top().mode, self.operand);
        let head = matches!(mode, Mode::Head | Mode::Guard);
        let until = word == b"while" && self.untils.pop_if(|until| *until == index).is_some();
        // `for try await a in b`
        let tries = head && !operand && self.last != Class::Assign && self.starts_value(index + 1);
        let top = self.top();
        let found = match word {
            b"while" if until => {
                top.begin();
                top.start = false;
                Class::Keyword
            }
            b"else" => {
                top.begin();
                top.mode = Mode::Head;
                top.start = after == b"if";
                Class::Keyword
            }
            b"catch" => {
                top.begin();
                (top.start, top.mode) = (false, Mode::Head);
                Class::Keyword
            }
            b"in" if head => {
                top.binds = false;
                Class::In
            }
            b"where" if head || mode == Mode::Case => {
                top.binds = false;
                Class::Where
            }
            b"where" if matches!(mode, Mode::Signature | Mode::Header) => {
                return Some((Class::Bounds, self.bounds_end(index + 1) - index));
            }
            b"case" if head => {
                top.binds = false;
                Class::Modifier
            }
            b"let" | b"var" if !(top.start && top.holds_statements()) => {
                (top.binds, top.start) = (true, false);
                Class::Modifier
            }
            b"try" | b"await" | b"unsafe" if tries && top.binds => {
                Class::Modifier
            }
            _ => return None,
        };
        Some((found, 1))
    }

    /// The word a statement begins with.
    fn opening(&mut self, index: usize) -> Option<(Class, usize)> {
        let (word, after) = (self.text(index), self.text(index + 1));
        let next = index + 1;
        let bracket = self.top().bracket;
        if self.modifies(index) {
            let count = if after == b"(" { self.past(next) - index } else { 1 };
            return Some((Class::Modifier, count));
        }
        if bracket == Bracket::Accessors && is_accessor(word) {
            let top = self.top();
            (top.start, top.mode) = (false, Mode::Signature);
            return Some((Class::Accessor, 1));
        }
        let (mut mode, mut binds, mut start, mut class, mut count) = (Mode::Plain, false, false, Class::Keyword, 1);
        match word {
            b"import" if self.is_word(next) => (class, count) = (Class::Import, self.line_end(index) - index),
            b"typealias" | b"associatedtype" | b"operator" | b"precedencegroup" if self.is_word(next) => {
                (class, count) = (Class::Alias, self.alias_end(index) - index);
            }
            b"let" | b"var" => (mode, binds) = (Mode::Binding, true),
            b"func" => (mode, self.names) = (Mode::Signature, Some(Class::Routine)),
            b"macro" if self.declares_too(index) => (mode, self.names) = (Mode::Signature, Some(Class::Routine)),
            b"init" | b"subscript" | b"deinit" if bracket == Bracket::Members => {
                (mode, class) = (Mode::Signature, Class::Routine);
                count += usize::from(word == b"init" && self.sort(next) == Sort::Postfix);
            }
            b"class" | b"struct" | b"enum" | b"protocol" | b"extension" | b"actor"
                if word != b"actor" || self.declares_too(index) =>
            {
                (mode, self.names, self.items) = (Mode::Header, Some(Class::Declared), word == b"enum");
            }
            b"case" if self.top().items => (mode, class) = (Mode::Items, Class::Modifier),
            b"case" => mode = Mode::Case,
            b"default" if after == b":" => mode = Mode::Case,
            b"if" | b"while" | b"switch" => mode = Mode::Head,
            b"guard" => mode = Mode::Guard,
            b"for" => (mode, binds) = (Mode::Head, true),
            b"do" | b"defer" => mode = Mode::Head,
            b"repeat" if after == b"{" => {
                mode = Mode::Head;
                self.untils.push(self.past(next));
            }
            b"return" | b"throw" => {}
            b"break" | b"continue" => {
                class = Class::Constant;
                count += usize::from(self.is_name(next) && !self.is_fresh(next));
            }
            b"fallthrough" => class = Class::Constant,
            // `yield a` in an accessor, `discard self`
            b"yield" | b"discard" if self.is_name(next) && self.starts_value(next) || word == b"yield" && after == b"&" => {
                class = Class::Prefix;
            }
            _ if after == b":" && matches!(self.text(index + 2), b"for" | b"while" | b"repeat" | b"if" | b"switch" | b"do") => {
                (class, count, start) = (Class::Modifier, 2, true);
            }
            _ => return None,
        }
        let top = self.top();
        (top.start, top.mode, top.binds, top.valued) = (start, mode, binds, false);
        Some((class, count))
    }

    /// The end of a declaration that runs nothing.
    fn alias_end(&self, index: usize) -> usize {
        let word = self.text(index);
        if word == b"precedencegroup" {
            return self.past(index + 2).max(index + 2);
        }
        if word == b"operator" {
            return self.line_end(index);
        }
        let mut end = index + 2;
        end += usize::from(self.sort(end) == Sort::Generics);
        if self.text(end) == b":" {
            end = self.type_end(end + 1).unwrap_or(end + 1);
            while self.text(end) == b"," {
                end = self.type_end(end + 1).unwrap_or(end + 1);
            }
        }
        if self.text(end) == b"=" {
            end = self.type_end(end + 1).unwrap_or_else(|| self.line_end(end));
        }
        if self.text(end) == b"where" { self.bounds_end(end + 1) } else { end }
    }

    /// `to a: A`, `_ a: A`, `a: A`, and `A` in a case of an `enum`.
    fn parameter(&mut self, index: usize) -> Option<(Class, usize)> {
        let binds = self.top().binds;
        let second = self.is_word(index + 1) && matches!(self.text(index + 2), b":" | b"," | b")");
        if second && (binds || self.text(index + 2) == b":") {
            return Some((Class::Modifier, 1));
        }
        let alone = matches!(self.text(index + 1), b":" | b"," | b")" | b"=");
        if self.text(index + 1) != b":" && !(binds && alone) {
            return None;
        }
        self.top().start = false;
        Some((if self.text(index) == b"_" { Class::Constant } else { Class::Declared }, 1))
    }

    /// A word where a value may stand.
    fn value(&mut self, index: usize) -> (Class, usize) {
        let (word, after) = (self.text(index), self.text(index + 1));
        let (operand, next) = (self.operand, index + 1);
        let marked = self.sort(next) == Sort::Postfix && matches!(after, b"?" | b"!");
        let class = match word {
            b"as" | b"is" => {
                let of = next + usize::from(word == b"as" && marked);
                let class = if operand { Class::Postfix } else { Class::Constant };
                return (class, self.type_end(of).unwrap_or(of) - index);
            }
            b"try" => return (Class::Prefix, 1 + usize::from(marked)),
            b"await" | b"consume" | b"copy" | b"borrow" | b"unsafe" | b"each" | b"repeat"
                if self.starts_value(next) && (word == b"await" || self.starts_name(next)) =>
            {
                Class::Prefix
            }
            b"if" | b"switch" | b"do" => {
                self.top().mode = Mode::Head;
                Class::Inline
            }
            b"nil" | b"true" | b"false" | b"_" => Class::Constant,
            // `any A.Type`
            b"any" | b"some" if self.is_name(next) && self.starts_value(next) => {
                return (Class::Constant, self.type_end(index).unwrap_or(next) - index);
            }
            _ if self.top().binds && !operand && !matches!(after, b"." | b"(") && self.is_name(index) => Class::Declared,
            _ if is_reserved(word) => Class::Other,
            _ => Class::Name,
        };
        (class, 1)
    }

    /// `#selector(a.b(_:))`, `#available(iOS 15, *)`, `#expect(a == b)`
    fn macro_name(&mut self, index: usize) -> (Class, usize) {
        let whole = self.past(index + 1).max(index + 1) - index;
        match self.text(index) {
            b"#selector" => (Class::Selector, whole),
            b"#available" | b"#unavailable" | b"#keyPath" | b"#hasSymbol" => (Class::Constant, whole),
            b"#file" | b"#fileID" | b"#filePath" | b"#line" | b"#column" | b"#function" | b"#dsohandle" | b"#isolation" => {
                (Class::Constant, 1)
            }
            _ => (Class::Name, 1),
        }
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let (op, sort, operand) = (self.text(index), self.sort(index), self.operand);
        // `reduce(0, +)`, `sorted(by: <)`
        let alone = !operand && matches!(self.text(index + 1), b")" | b"," | b"]");
        let class = match sort {
            _ if alone => Class::Constant,
            Sort::Postfix if operand && !(self.starts_value(index + 1) && !matches!(op, b"!" | b"?" | b"...")) => Class::Postfix,
            Sort::Prefix if !operand => Class::Prefix,
            _ if op == b"?" && operand => Class::Choice,
            _ if operand && op.ends_with(b"=") && level(op) == Level::Own => Class::Assign,
            _ if operand => Class::Infix(level(op)),
            _ if op == b"..." => Class::Constant,
            _ => Class::Prefix,
        };
        (class, 1)
    }

    fn mark(&mut self, index: usize) -> (Class, usize) {
        let (op, next, operand) = (self.text(index), index + 1, self.operand);
        let (mode, choices, bracket) = (self.top().mode, self.top().choices, self.top().bracket);
        if op != b"{" {
            if let Some(end) = self.extended(index) {
                self.top().start = false;
                return (Class::Type, end - index);
            }
        }
        if op == b"@" && self.is_word(next) {
            // `(@convention(c) () -> Int).self`
            let valued = matches!(bracket, Bracket::Group | Bracket::Call | Bracket::Index | Bracket::List);
            return match valued.then(|| self.type_end(index)).flatten() {
                Some(end) => (Class::Constant, end - index),
                None => self.attribute(index),
            };
        }
        let begins = std::mem::replace(&mut self.top().start, false);
        let class = match op {
            b"(" | b"[" | b"{" => {
                self.top().start = begins;
                return self.open(index);
            }
            b")" | b"]" | b"}" => self.close(index),
            b"," => Class::Comma,
            b";" => Class::End,
            b"=" => Class::Assign,
            b"->" => {
                let end = self.type_end(next).unwrap_or(next);
                return (Class::Result, end - index);
            }
            b"." if operand => Class::Dot,
            b"." if self.is_word(next) => return (Class::Implicit, 2),
            b"\\" => return (Class::KeyPath, self.path_end(index) - index),
            b":" if mode == Mode::Header => Class::Colon,
            b":" if choices > 0 => Class::Otherwise,
            b":" if mode == Mode::Case => Class::Colon,
            b":" if self.top().binds || bracket == Bracket::Params => {
                return (Class::Kind, self.type_end(next).unwrap_or(next) - index);
            }
            // `[:]`
            b":" if self.text(next) == b"]" && !operand => Class::Constant,
            b":" => Class::Pair,
            _ => Class::Other,
        };
        (class, 1)
    }

    /// The end of `\A.b?.c[0]`, whose parts all touch.
    fn path_end(&self, index: usize) -> usize {
        let mut end = index + 1;
        while self.touches(end) {
            end = match self.sort(end) {
                Sort::Word | Sort::Generics | Sort::Postfix => end + 1,
                Sort::Mark if self.text(end) == b"." => end + 1,
                Sort::Mark if self.text(end) == b"[" => self.past(end).max(end + 1),
                Sort::Mark if self.text(end) == b"(" && end == index + 1 => self.past(end).max(end + 1),
                _ => break,
            };
        }
        end
    }

    /// `@A.b`, and `@objc(a)`. Only what has a capital letter is declared in
    /// Swift itself, and only that takes values.
    fn attribute(&mut self, index: usize) -> (Class, usize) {
        let end = self.attribute_end(index);
        let mut open = index + 2;
        while open < end && self.text(open) != b"(" {
            open += 1;
        }
        let last = self.text(open - 1);
        let takes = open < end && (last.first().is_some_and(u8::is_ascii_uppercase) || self.sort(open - 1) == Sort::Generics);
        (Class::Attribute, if takes { open } else { end } - index)
    }

    /// True for `(_:to:)`, which tells functions of one name apart.
    fn labels_only(&self, index: usize) -> bool {
        let (mut at, end) = (index + 1, self.past(index));
        while at + 2 < end && self.is_word(at) && self.text(at + 1) == b":" {
            at += 2;
        }
        at > index + 1 && at + 1 == end
    }

    fn open(&mut self, index: usize) -> (Class, usize) {
        let (operand, last, end) = (self.operand && !self.is_fresh(index), self.last, self.past(index));
        let count = end.max(index + 1) - index;
        let top = self.top();
        let (mode, turn, binds, outer) = (top.mode, top.turn, top.binds, top.bracket);
        let start = std::mem::replace(&mut top.start, false);
        let inner = match self.text(index) {
            // `{ @MainActor (a) in }` takes `a`; `@A(a)` is given it.
            b"(" if last == Class::Attribute && (turn.is_none() || self.touches(index)) => {
                self.top().start = start;
                Bracket::Given
            }
            b"(" if mode == Mode::Signature && matches!(last, Class::Routine | Class::Bounds | Class::Accessor) => Bracket::Params,
            b"(" if mode == Mode::Items && last == Class::Item || turn.is_some() => Bracket::Params,
            b"(" if operand && self.labels_only(index) => return (Class::Postfix, count),
            b"(" if operand => Bracket::Call,
            // `(Int) -> Void` as a value
            b"(" if matches!(self.text(self.effects_end(end)), b"->") => {
                return (Class::Constant, self.type_end(index).unwrap_or(end) - index);
            }
            b"(" => Bracket::Group,
            b"[" if outer == Bracket::Taking && turn.is_some() => Bracket::Captures,
            b"[" if operand => Bracket::Index,
            // `[Int]()`, `[Int].self`
            b"[" if self.touches(end) && matches!(self.text(end), b"(" | b".") && self.lists_types(index) => return (Class::Constant, count),
            b"[" => Bracket::List,
            _ => return (self.brace(index), 1),
        };
        let mut frame = Frame::new(inner, index);
        match inner {
            Bracket::Params => frame.binds = mode != Mode::Items,
            Bracket::Group | Bracket::Call | Bracket::List => frame.binds = binds && turn.is_none(),
            _ => {}
        }
        frame.rebinds = frame.binds;
        self.frames.push(frame);
        (Class::Open(inner), 1)
    }

    /// True for `[A]` and `[A: B]`, where `A` is a type.
    fn lists_types(&self, index: usize) -> bool {
        let last = self.past(index).saturating_sub(1);
        let named = |at: usize| !self.is_word(at) || self.text(at)[0].is_ascii_uppercase() || qualifies(self.text(at));
        let first = self.type_end(index + 1).filter(|_| named(index + 1));
        match first {
            Some(end) if self.text(end) == b":" => self.type_end(end + 1) == Some(last) && named(end + 1),
            Some(end) => end == last,
            None => false,
        }
    }

    /// What the `{` at `index` opens.
    fn brace(&mut self, index: usize) -> Class {
        let (operand, last, end) = (self.operand, self.last, self.past(index));
        let observed = operand && self.accesses(index);
        let (mode, valued) = (self.top().mode, self.top().valued);
        let turn = self.turn(index);
        let declared = mode == Mode::Binding && !valued && operand;
        let bracket = match mode {
            Mode::Header => Bracket::Members,
            Mode::Signature | Mode::Binding if self.accesses(index) && (mode == Mode::Signature || observed) => Bracket::Accessors,
            Mode::Signature if last != Class::Assign => Bracket::Block,
            _ if declared => Bracket::Block,
            Mode::Head if !(operand && self.takes_closure(end)) => Bracket::Block,
            _ if turn.is_some() => Bracket::Taking,
            _ => Bracket::Closure,
        };
        if matches!(bracket, Bracket::Block | Bracket::Members | Bracket::Accessors) {
            let top = self.top();
            (top.mode, top.binds) = (Mode::Plain, false);
        }
        let mut frame = Frame::new(bracket, index);
        frame.items = bracket == Bracket::Members && std::mem::take(&mut self.items);
        frame.turn = turn.filter(|_| bracket == Bracket::Taking);
        (frame.binds, frame.rebinds) = (bracket == Bracket::Taking, bracket == Bracket::Taking);
        self.frames.push(frame);
        Class::Open(bracket)
    }

    /// True when a `{ ... }` before `end` in the head of an `if` is no block: the
    /// head goes on after it.
    fn takes_closure(&self, end: usize) -> bool {
        let text = self.text(end);
        match self.sort(end) {
            Sort::Infix | Sort::Postfix => true,
            Sort::Mark => matches!(text, b"," | b".") || matches!(text, b"{" | b"(") && !self.is_fresh(end),
            Sort::Word => matches!(text, b"as" | b"is"),
            _ => false,
        }
    }

    /// True for the `{` before `get`, `didSet` and the like.
    fn accesses(&self, index: usize) -> bool {
        let mut at = index + 1;
        loop {
            match self.text(at) {
                b"@" => at = self.attribute_end(at),
                word if self.is_word(at) && is_modifier(word) => at += 1,
                _ => break,
            }
        }
        let (word, after) = (self.text(at), self.text(at + 1));
        let ends = self.is_fresh(at + 1) && !matches!(after, b"." | b"=" | b"?");
        let next = self.is_word(at + 1) && (is_accessor(after) || is_effect(after) || is_modifier(after));
        let named = after == b"(" && matches!(word, b"set" | b"willSet" | b"didSet" | b"init") && self.text(self.past(at + 1)) == b"{";
        self.is_word(at) && is_accessor(word) && (ends || next || named || matches!(after, b"{" | b"}" | b";"))
    }

    /// The `in` of the closure that opens at `index`, if it has one.
    fn turn(&self, index: usize) -> Option<usize> {
        let mut at = index + 1;
        while self.text(at) == b"@" && self.is_word(at + 1) {
            at = self.attribute_end(at);
        }
        if self.text(at) == b"[" {
            at = self.past(at);
        }
        if self.text(at) == b"(" {
            at = self.past(at);
        } else {
            while self.is_name(at) && !matches!(self.text(at), b"async") {
                at += 1;
                if self.text(at) != b"," {
                    break;
                }
                at += 1;
            }
        }
        at = self.effects_end(at);
        if self.text(at) == b"->" {
            at = self.type_end(at + 1)?;
        }
        (self.text(at) == b"in" && at > index + 1).then_some(at)
    }

    fn close(&mut self, index: usize) -> Class {
        let open = self.mates[index];
        match self.frames.iter().rposition(|frame| frame.open == open && open != index) {
            Some(at) => {
                let bracket = self.frames[at].bracket;
                self.frames.truncate(at);
                Class::Close(bracket)
            }
            None => Class::Other,
        }
    }

    /// Remembers what the token from `index` to `next` means for the next one.
    fn follow(&mut self, class: Class, index: usize, next: usize) {
        let value = matches!(self.text(index), b"return") && self.is_word(next);
        let returns = value && (is_statement(self.text(next)) || is_declaration(self.text(next)) || self.modifies(next));
        self.operand = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Unquote | Class::Postfix | Class::Implicit => true,
            Class::KeyPath | Class::Selector | Class::Declared | Class::Kind => self.top().mode != Mode::Header,
            Class::Item => true,
            Class::Close(bracket) => {
                matches!(bracket, Bracket::Group | Bracket::Call | Bracket::List | Bracket::Index | Bracket::Closure | Bracket::Taking)
            }
            _ => false,
        };
        // `{ get set }`
        let accesses = self.is_word(next) && (is_accessor(self.text(next)) || self.modifies(next));
        let top = self.frames.last_mut().expect("the file has a frame");
        if accesses && top.bracket == Bracket::Accessors && matches!(class, Class::Accessor | Class::Modifier) {
            top.begin();
        }
        self.done = match class {
            Class::Import | Class::Alias | Class::Close(Bracket::Params | Bracket::Block | Bracket::Accessors) => true,
            Class::Routine | Class::Result | Class::Bounds | Class::Accessor => true,
            Class::Modifier => top.mode == Mode::Signature,
            Class::Type => top.mode != Mode::Header,
            Class::Keyword => returns,
            _ => false,
        };
        self.last = class;
        let statements = top.holds_statements();
        match class {
            Class::Choice => top.choices += 1,
            Class::Otherwise => top.choices -= 1,
            Class::Close(Bracket::Block | Bracket::Members | Bracket::Accessors) if statements => top.begin(),
            // What stands after the parameters of a closure are statements.
            Class::In if top.turn == Some(index) => {
                top.turn = None;
                top.begin();
            }
            Class::Colon if top.mode == Mode::Case => top.begin(),
            Class::End => top.begin(),
            Class::Assign => (top.binds, top.valued) = (false, true),
            Class::Comma => {
                (top.choices, top.valued) = (0, false);
                top.start = !statements;
                top.binds = top.mode == Mode::Binding || top.rebinds && !statements;
            }
            _ => {}
        }
    }
}
