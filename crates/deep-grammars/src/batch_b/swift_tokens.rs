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
}
