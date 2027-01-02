//! Where each PHP token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! What a PHP token is depends on what stands around it: `{` opens statements,
//! a type, the arms of a `match` or the hooks of a property, `:` begins a
//! block, ends a case or names a type, `&` is an operator or none, and the
//! words of the language are names behind a `->`. The cutter has the whole file
//! with its brackets paired, so it looks at what follows and decides each of
//! these once. Neither reader has to, and both cut a file at the same places.
//!
//! What names nothing that runs is one token: a type, `instanceof A`, a label,
//! `use A\b;`, `global $a`, the captures of a closure.

use super::php_scan::{level, pairs, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    /// `<?php`
    Tag,
    /// What is no PHP.
    Markup,
    /// A `;`, and the `?>` that stands for one.
    End,
    /// `$a`
    Variable,
    /// Also the `a` of `$b->a`.
    Name,
    /// The `a` of `a: b` in a call.
    Key,
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// The quote before a string with code in it, and the one after it.
    Quote,
    Unquote,
    Piece,
    /// `$a`, `$a[0]` and `$a->b` in a string.
    Reference,
    /// Also `<?=`, which is an `echo`.
    Keyword,
    /// `namespace A`
    Namespace,
    /// `use A\b`, `use function A\b as c`
    Import,
    /// `break 2`, `goto a`, `global $a`, `declare(a=1)`
    Directive,
    /// What stands before a declaration or after its parameters: `static`, `&`,
    /// `use ($a)`, `: A`.
    Modifier,
    /// `a:`
    Label,
    /// Before the name it declares, and in the header of a type.
    Type,
    /// The name of a type, a parameter, a property or a constant.
    Declared,
    /// The name of a function.
    Routine,
    /// A value of an `enum`.
    Item,
    /// `use A, B;` in a type.
    Traits,
    Open(Bracket),
    Close(Bracket),
    Comma,
    /// Before a block without braces, and after a `case`.
    Colon,
    /// `?` and its `:`.
    Choice,
    Otherwise,
    Arrow,
    Assign,
    Infix(Level),
    /// An operator before a value, also `(int)` and `clone`.
    Prefix,
    /// `++`, `instanceof A`, `(...)`
    Postfix,
    /// `->`, `?->`, `::`
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    /// A value, and the name in `$a->{b}`.
    Group,
    Call,
    /// `[a]`, `array(a)`, `list($a)`
    List,
    Index,
    Params,
    /// What a statement tests, goes through or catches.
    Head,
    Block,
    /// The body of a type.
    Members,
    /// The arms of a `match`.
    Arms,
    /// `{ get => a; }` after a property.
    Hooks,
    /// `#[A(b)]`
    Attribute,
    /// `{$a}` and `${a}` in a string.
    Code,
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
    /// What the next `{` opens, if a word has decided that.
    body: Option<Bracket>,
    /// `class` and its like have been read, and their body has not.
    header: bool,
    /// How many `?` wait for their `:`.
    choices: u32,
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
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let raw = scan(src);
    let cap = raw.len() / 2 + 1;
    let (mut code, mut gaps) = (Vec::with_capacity(cap), Vec::with_capacity(cap));
    for token in raw {
        let apart = matches!(token.sort, Sort::Blank | Sort::Comment | Sort::Tag | Sort::Markup);
        if apart { gaps.push(token) } else { code.push(token) }
    }
    let mates = pairs(src, &code);
    let mut cutter = Cutter { src, code, mates, frames: Vec::with_capacity(16), last: Class::End, operand: false };
    cutter.frames.push(Frame::new(Bracket::Block, usize::MAX));
    let (mut index, mut found) = (0, Vec::with_capacity(cutter.code.len()));
    while index < cutter.code.len() {
        let (class, count) = cutter.class(index);
        let count = count.clamp(1, cutter.code.len() - index);
        let end = cutter.code[index + count - 1].end;
        found.push(Token { class, start: cutter.code[index].start, end });
        cutter.follow(class, index + count - 1);
        index += count;
    }
    join(found, gaps)
}

/// The tokens with what stands between them.
fn join(found: Vec<Token>, gaps: Vec<Raw>) -> Vec<Token> {
    let kept = |gap: Raw| {
        let class = match gap.sort {
            Sort::Comment => Class::Comment,
            Sort::Tag => Class::Tag,
            Sort::Markup => Class::Markup,
            _ => Class::Blank,
        };
        Token { class, start: gap.start, end: gap.end }
    };
    let (mut all, mut gaps) = (Vec::with_capacity(found.len() + gaps.len()), gaps.into_iter().peekable());
    for token in found {
        while let Some(gap) = gaps.next_if(|gap| gap.start < token.end) {
            // A comment in `A /* b */ | B` is part of that token.
            if gap.start < token.start {
                all.push(kept(gap));
            }
        }
        all.push(token);
    }
    all.extend(gaps.map(kept));
    all
}

impl Frame {
    fn new(bracket: Bracket, open: usize) -> Frame {
        Frame { bracket, open, body: None, header: false, choices: 0 }
    }
}

/// Stack-allocated lowercase token text for ASCII keyword checks without heap allocation.
#[derive(Copy, Clone)]
struct Lower {
    buf: [u8; 24],
    len: u8,
}

impl Lower {
    const EMPTY: Self = Self { buf: [0; 24], len: 0 };

    #[inline]
    fn from_bytes(bytes: &[u8]) -> Self {
        if bytes.len() > 24 {
            return Self { buf: [0; 24], len: 25 };
        }
        let mut buf = [0u8; 24];
        for (dst, &b) in buf.iter_mut().zip(bytes) {
            *dst = b.to_ascii_lowercase();
        }
        Self { buf, len: bytes.len() as u8 }
    }

    #[inline]
    fn as_slice(&self) -> &[u8] {
        if self.len > 24 { b"\0" } else { &self.buf[..self.len as usize] }
    }
}

fn is_modifier(word: &[u8]) -> bool {
    matches!(word, b"abstract" | b"final" | b"public" | b"private" | b"protected" | b"readonly" | b"static" | b"var")
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    /// The words of the language may be written in any case.
    #[inline]
    fn lower(&self, index: usize) -> Lower {
        Lower::from_bytes(self.text(index))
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

    /// The index after the bracket at `index`, or `index` if none opens there.
    fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |mate| if *mate > index { mate + 1 } else { index })
    }

    /// How many tokens stand before the `;` or the `{` after `index`.
    fn until(&self, index: usize, ends: &[&[u8]]) -> usize {
        let ends = |at: &usize| self.sort(*at) == Sort::Leave || ends.contains(&self.text(*at));
        (index + 1..self.code.len()).find(ends).unwrap_or(self.code.len()) - index
    }

    /// The index after the type at `index`: `?A`, `A|B`, `(A&B)|null`. The `&`
    /// of `A &$b` is no part of it.
    fn type_end(&self, index: usize) -> usize {
        let mut at = index;
        loop {
            at += usize::from(self.text(at) == b"?");
            at = if self.is_word(at) { at + 1 } else { self.past(at) };
            let more = matches!(self.text(at), b"|" | b"&") && (self.is_word(at + 1) || self.text(at + 1) == b"(");
            if !more {
                return at;
            }
            at += 1;
        }
    }

    /// True when a statement or a member may begin after the last token.
    fn begins(&self) -> bool {
        let block = |bracket: Bracket| matches!(bracket, Bracket::Block | Bracket::Members | Bracket::Hooks);
        match self.last {
            Class::End | Class::Colon | Class::Label | Class::Traits | Class::Directive | Class::Modifier => true,
            Class::Open(bracket) => block(bracket),
            Class::Close(bracket) => block(bracket) || matches!(bracket, Bracket::Head | Bracket::Attribute),
            _ => false,
        }
    }

    /// True when the type of a parameter or a property, or what stands before
    /// it, may follow.
    fn names_type(&mut self) -> bool {
        match self.top().bracket {
            Bracket::Params => matches!(self.last, Class::Open(_) | Class::Comma | Class::Modifier | Class::Close(Bracket::Attribute)),
            Bracket::Members => self.begins(),
            _ => false,
        }
    }

    /// What the token at `index` is, and how many it takes together.
    fn class(&mut self, index: usize) -> (Class, usize) {
        let class = match self.sort(index) {
            Sort::Leave => Class::End,
            Sort::Echo => Class::Keyword,
            Sort::Number => Class::Constant,
            Sort::Cast => Class::Prefix,
            Sort::Text => Class::Text,
            Sort::Broken => Class::Broken,
            Sort::Quote => Class::Quote,
            Sort::Unquote => Class::Unquote,
            Sort::Piece => Class::Piece,
            Sort::Reference => Class::Reference,
            Sort::Code => Class::Open(Bracket::Code),
            Sort::CodeEnd => self.closed(index),
            Sort::Variable => {
                let declares = matches!(self.top().bracket, Bracket::Members | Bracket::Params);
                let caught = matches!(self.last, Class::Type);
                if self.last != Class::Dot && (declares && self.last != Class::Assign || caught) { Class::Declared } else { Class::Variable }
            }
            Sort::Word => return self.word(index),
            Sort::Operator => return self.operator(index),
            _ => Class::Other,
        };
        (class, 1)
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let (bracket, begins) = (self.top().bracket, self.begins());
        let next = self.text(index + 1);
        if self.last == Class::Dot {
            return (Class::Name, 1);
        }
        let before = if index > 0 { self.lower(index - 1) } else { Lower::EMPTY };
        let ahead = if index > 1 { self.lower(index - 2) } else { Lower::EMPTY };
        match self.last {
            Class::Keyword if before.as_slice() == b"function" => return (Class::Routine, 1),
            Class::Modifier if before.as_slice() == b"&" && ahead.as_slice() == b"function" => return (Class::Routine, 1),
            Class::Keyword if before.as_slice() == b"case" && bracket == Bracket::Members => return (Class::Item, 1),
            Class::Open(Bracket::Call) | Class::Comma if next == b":" && bracket == Bracket::Call => return (Class::Key, 2),
            _ => {}
        }
        // `const A = 1`, but no `$a = B = 1`.
        if next == b"=" && !self.operand {
            return (Class::Declared, 1);
        }
        if self.top().header {
            return self.heading(index);
        }
        if bracket == Bracket::Hooks {
            let named = begins && !is_modifier(self.lower(index).as_slice());
            return (if named { Class::Routine } else { Class::Modifier }, 1);
        }
        let word = self.lower(index);
        if let Some(found) = self.names_type().then(|| self.member(index, word.as_slice())).flatten() {
            return found;
        }
        self.keyword(index, word.as_slice()).unwrap_or((Class::Name, 1))
    }

    /// A word between `class` and the body of it.
    fn heading(&mut self, index: usize) -> (Class, usize) {
        match self.lower(index).as_slice() {
            b"extends" | b"implements" => (Class::Keyword, 1),
            _ if self.last == Class::Keyword && matches!(self.lower(index - 1).as_slice(), b"class" | b"interface" | b"trait" | b"enum") => {
                (Class::Declared, 1)
            }
            _ => (Class::Type, 1),
        }
    }

    /// A word among the members of a type or the parameters of a function.
    fn member(&mut self, index: usize, word: &[u8]) -> Option<(Class, usize)> {
        let members = self.top().bracket == Bracket::Members;
        let visible = matches!(word, b"public" | b"protected" | b"private") && self.text(index + 1) == b"(";
        Some(match word {
            // `private(set)`
            _ if visible && self.text(index + 3) == b")" => (Class::Modifier, 4),
            _ if is_modifier(word) => (Class::Modifier, 1),
            _ if !members => (Class::Type, self.type_end(index) - index),
            b"function" | b"const" | b"case" => return None,
            b"use" => {
                let end = index + self.until(index, &[b";", b"{"]);
                (Class::Traits, self.past(end).max(end) - index)
            }
            _ => (Class::Type, self.type_end(index) - index),
        })
    }

    /// True for a word that begins the declaration of a type.
    fn declares(&self, index: usize) -> bool {
        let named = self.is_word(index + 1);
        match self.lower(index).as_slice() {
            b"class" | b"interface" | b"trait" => named,
            b"enum" => named && matches!(self.lower(index + 2).as_slice(), b"{" | b":" | b"implements"),
            _ => false,
        }
    }

    fn keyword(&mut self, index: usize, word: &[u8]) -> Option<(Class, usize)> {
        let begins = self.begins();
        let before = if index > 0 { self.lower(index - 1) } else { Lower::EMPTY };
        let follows = self.lower(index + 1);
        let next = follows.as_slice();
        let made = self.last == Class::Keyword && before.as_slice() == b"new";
        let function = matches!(next, b"function" | b"fn");
        Some(match word {
            // `new class`, `new #[A] readonly class`
            b"class" if made || matches!(next, b"{" | b"(" | b"extends" | b"implements") => {
                let top = self.top();
                (top.body, top.header) = (Some(Bracket::Members), true);
                (Class::Keyword, 1)
            }
            b"readonly" if made => (Class::Modifier, 1),
            _ if made => return None,
            b"class" | b"interface" | b"trait" | b"enum" if self.declares(index) => {
                let top = self.top();
                (top.body, top.header) = (Some(Bracket::Members), true);
                (Class::Keyword, 1)
            }
            b"abstract" | b"final" | b"readonly" if next != b"(" => (Class::Modifier, 1),
            // `static fn`
            b"static" if function => {
                self.top().body = Some(Bracket::Block).filter(|_| next == b"function");
                (Class::Keyword, 2)
            }
            b"static" if begins && self.sort(index + 1) == Sort::Variable => (Class::Keyword, 1),
            b"function" => {
                self.top().body = Some(Bracket::Block);
                (Class::Keyword, 1)
            }
            b"fn" if matches!(next, b"(" | b"&") => (Class::Keyword, 1),
            // The type of a constant, and what a `catch` takes.
            _ if self.last == Class::Keyword && before.as_slice() == b"const" => (Class::Type, self.type_end(index) - index),
            _ if self.last == Class::Open(Bracket::Head) && index > 1 && self.lower(index - 2).as_slice() == b"catch" => {
                (Class::Type, self.type_end(index) - index)
            }
            b"use" if next == b"(" => (Class::Modifier, self.past(index + 1) - index),
            b"use" if begins => (Class::Import, self.until(index, &[b";"])),
            b"namespace" if begins => (Class::Namespace, 1 + usize::from(self.is_word(index + 1))),
            b"declare" | b"__halt_compiler" if next == b"(" => (Class::Directive, self.past(index + 1) - index),
            b"enddeclare" => (Class::Directive, 1),
            b"global" | b"goto" | b"break" | b"continue" => (Class::Directive, self.until(index, &[b";", b"}"])),
            b"yield" if next == b"from" => (Class::Keyword, 2),
            b"const" | b"echo" | b"return" | b"throw" | b"yield" | b"new" | b"include" | b"include_once" | b"require" | b"require_once" => {
                (Class::Keyword, 1)
            }
            b"if" | b"elseif" | b"for" | b"foreach" | b"while" | b"switch" | b"catch" | b"as" => (Class::Keyword, 1),
            b"else" | b"do" | b"try" | b"finally" => (Class::Keyword, 1),
            b"endif" | b"endfor" | b"endforeach" | b"endwhile" | b"endswitch" => (Class::Keyword, 1),
            b"unset" if next == b"(" => (Class::Keyword, 1),
            b"case" => (Class::Keyword, 1),
            b"default" if matches!(next, b":" | b";" | b"=>" | b",") => (Class::Keyword, 1),
            b"match" if next == b"(" && self.text(self.past(index + 1)) == b"{" => {
                self.top().body = Some(Bracket::Arms);
                (Class::Keyword, 1)
            }
            b"instanceof" if self.is_word(index + 1) && self.text(index + 2) != b"::" => (Class::Postfix, 2),
            b"instanceof" => (Class::Infix(Level::Compare), 1),
            b"and" | b"or" | b"xor" => (Class::Infix(Level::Late), 1),
            b"print" | b"clone" => (Class::Prefix, 1),
            b"array" | b"list" if next == b"(" => (Class::Open(Bracket::List), 2),
            b"exit" | b"die" if next != b"(" => (Class::Constant, 1),
            _ if begins && next == b":" => (Class::Label, 2),
            _ => return None,
        })
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let (op, operand, last) = (self.text(index), self.operand, self.last);
        let bracket = self.top().bracket;
        let returns = matches!(last, Class::Close(Bracket::Params)) || last == Class::Modifier && self.text(index - 1) == b")";
        let class = match op {
            b"(" if operand && self.text(index + 1) == b"..." && self.text(index + 2) == b")" => return (Class::Postfix, 3),
            // `(A&B)|null $a`
            b"(" if self.names_type() => return (Class::Type, self.type_end(index) - index),
            b"(" | b"[" | b"{" | b"#[" => Class::Open(self.opened(index)),
            b")" | b"]" | b"}" => self.closed(index),
            b";" => Class::End,
            b"," => Class::Comma,
            b"->" | b"?->" | b"::" => Class::Dot,
            b"=>" => Class::Arrow,
            b"++" | b"--" => if operand { Class::Postfix } else { Class::Prefix },
            b":" if returns => return (Class::Modifier, self.type_end(index + 1) - index),
            // `enum A: string`
            b":" if self.top().header => return (Class::Modifier, 2),
            b":" if self.top().choices > 0 => Class::Otherwise,
            b":" => Class::Colon,
            b"?" if operand && self.text(index + 1) == b":" => return (Class::Infix(Level::Null), 2),
            b"?" if operand => Class::Choice,
            b"?" => return (Class::Type, self.type_end(index) - index),
            b"&" | b"..." if bracket == Bracket::Params && !operand => Class::Modifier,
            b"&" if last == Class::Keyword && matches!(self.lower(index - 1).as_slice(), b"function" | b"fn") => Class::Modifier,
            b"&" if bracket == Bracket::Hooks => Class::Modifier,
            _ if operand => match level(op) {
                Some(level) => Class::Infix(level),
                None if op.ends_with(b"=") => Class::Assign,
                None => Class::Other,
            },
            b"=" => Class::Assign,
            b"!" | b"-" | b"+" | b"~" | b"@" | b"&" | b"$" | b"..." => Class::Prefix,
            _ => Class::Other,
        };
        (class, 1)
    }

    /// What the closer at `index` ends, with all that was left open in it. One
    /// without an opener closes nothing.
    fn closed(&mut self, index: usize) -> Class {
        let mate = self.mates[index];
        let Some(frame) = self.frames.iter().rposition(|frame| frame.open == mate) else { return Class::Other };
        self.frames.truncate(frame + 1);
        Class::Close(self.top().bracket)
    }

    /// What the bracket at `index` opens.
    fn opened(&mut self, index: usize) -> Bracket {
        let (last, operand) = (self.last, self.operand);
        let before = if index > 0 { self.lower(index - 1) } else { Lower::EMPTY };
        let bracket = self.top().bracket;
        match self.text(index) {
            b"#[" => Bracket::Attribute,
            b"[" if operand => Bracket::Index,
            b"[" => Bracket::List,
            b"{" if last == Class::Dot || last == Class::Prefix && before.as_slice() == b"$" => Bracket::Group,
            // `$a{0}`
            b"{" if last == Class::Variable && self.code[index - 1].end == self.code[index].start => Bracket::Index,
            b"{" => {
                let top = self.top();
                top.header = false;
                let body = top.body.take();
                let hooks = matches!(bracket, Bracket::Members | Bracket::Params);
                body.unwrap_or(if hooks { Bracket::Hooks } else { Bracket::Block })
            }
            _ if last == Class::Routine || last == Class::Keyword && matches!(before.as_slice(), b"function" | b"fn") => Bracket::Params,
            _ if last == Class::Modifier && before.as_slice() == b"&" => Bracket::Params,
            _ if last == Class::Keyword => match before.as_slice() {
                b"if" | b"elseif" | b"for" | b"foreach" | b"while" | b"switch" | b"catch" | b"match" => Bracket::Head,
                b"unset" | b"class" => Bracket::Call,
                _ => Bracket::Group,
            },
            _ if operand => Bracket::Call,
            _ => Bracket::Group,
        }
    }

    fn follow(&mut self, class: Class, index: usize) {
        self.operand = match class {
            Class::Name | Class::Variable | Class::Constant | Class::Text | Class::Broken | Class::Unquote | Class::Postfix => true,
            Class::Declared | Class::Item | Class::Reference => true,
            Class::Close(bracket) => {
                matches!(bracket, Bracket::Group | Bracket::Call | Bracket::List | Bracket::Index | Bracket::Arms)
            }
            _ => false,
        };
        self.last = class;
        match class {
            Class::Open(bracket) => self.frames.push(Frame::new(bracket, index)),
            Class::Close(_) if self.frames.len() > 1 => drop(self.frames.pop()),
            Class::Choice => self.top().choices += 1,
            Class::Otherwise => self.top().choices -= 1,
            Class::End => {
                let top = self.top();
                *top = Frame::new(top.bracket, top.open);
            }
            Class::Comma => self.top().choices = 0,
            _ => {}
        }
    }
}
