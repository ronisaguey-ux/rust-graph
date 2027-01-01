//! Where each MATLAB token ends and what it is, for the grammar and for the
//! lexer-side reader. Std only.
//!
//! `a (1)` is a call or an element after a value and a group elsewhere, `a = 1`
//! assigns in a statement and names an argument in a call, `properties` is a
//! block only in a class, and a function may or may not have an `end`. The
//! cutter has the whole file with its brackets and blocks paired and decides
//! each of these once. Neither reader has to, and both cut a file at the same
//! places.
//!
//! What names nothing that runs is one token: `(Access = private)`, the size and
//! the type of a field, a method that is only declared. So are `@a.b` and the
//! whole name in `function get.a`.

use super::matlab_scan::{is_end, level, scan, Level, Raw, Sort};

/// What a token is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    Blank,
    Comment,
    Newline,
    /// The blank between two elements.
    Space,
    Name,
    /// The `a` of `f(a = b)`.
    Key,
    /// A number, the `:` of `a(:)`, the `~` of `[~, a]`, the `end` of `a(end)`.
    Constant,
    Text,
    /// Text that never closes.
    Broken,
    /// `@a.b`
    Handle,
    /// `a@b.c`: the function `a` of the base `b.c`.
    Inherited,
    /// The `hold` of `hold on`.
    Command,
    /// The `on` of `hold on`.
    Argument,
    Keyword,
    /// The `function` of one that ends where the next begins.
    Header,
    /// `properties`, `methods`, `events`, `enumeration`, `arguments`
    Members,
    /// `(Access = private)`, and the size and the type of a field.
    Attribute,
    /// A method without a body, an event, a value of an `enumeration`.
    Signature,
    /// The `@` of `@(a) b`.
    Closure,
    Declared,
    /// The name of a function: `a`, `get.a`.
    Routine,
    /// The name of a class.
    Type,
    Base,
    /// The `<` and the `&` between bases.
    Inherits,
    /// `break`, `continue`
    Jump,
    Open(Bracket),
    Close(Bracket),
    Comma,
    Semicolon,
    /// The `=` between a name and what it is unless it is passed.
    Pair,
    /// `=`, `+=`
    Assign,
    Infix(Level),
    /// An operator before a value.
    Prefix,
    /// `'`, `.'`, `++` after a value.
    Postfix,
    Dot,
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bracket {
    Group,
    /// `a(b)`, which calls or picks an element.
    Call,
    Params,
    /// The `[a, b]` of `function [a, b] = c`.
    Outputs,
    Matrix,
    Cell,
    /// `a{b}`
    Element,
    /// `a.(b)`
    Field,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub class: Class,
    pub start: usize,
    pub end: usize,
}

/// What a word that closes or continues a block belongs to: nothing for `end`,
/// which closes any.
fn opener(word: &[u8]) -> Option<&'static [&'static [u8]]> {
    Some(match word {
        b"else" | b"elseif" | b"endif" => &[b"if"],
        b"case" | b"otherwise" | b"endswitch" => &[b"switch"],
        b"catch" | b"end_try_catch" => &[b"try"],
        b"unwind_protect_cleanup" | b"end_unwind_protect" => &[b"unwind_protect"],
        b"until" => &[b"do"],
        b"endwhile" => &[b"while"],
        b"endfor" => &[b"for", b"parfor"],
        b"endparfor" => &[b"parfor"],
        b"endspmd" => &[b"spmd"],
        b"endfunction" => &[b"function"],
        b"endclassdef" => &[b"classdef"],
        b"endproperties" => &[b"properties"],
        b"endmethods" => &[b"methods"],
        b"endevents" => &[b"events"],
        b"endenumeration" => &[b"enumeration"],
        b"endarguments" => &[b"arguments"],
        b"end" => &[],
        _ => return None,
    })
}

struct Blocks {
    /// The index of the bracket or the word that each belongs to.
    mates: Vec<usize>,
    /// The word of the block around each token.
    inside: Vec<Option<usize>>,
    /// A word closes a function.
    ends: bool,
}

#[inline]
fn raw_text<'a>(src: &'a [u8], code: &[Raw], index: usize) -> &'a [u8] {
    code.get(index).map_or(&b""[..], |token| &src[token.start..token.end])
}

impl Blocks {
    /// Pairs the words of the blocks. If no function has an `end`, each goes on
    /// to the next one.
    fn find(src: &[u8], code: &[Raw], mates: &[usize]) -> Blocks {
        let whole = code.iter().any(|token| {
            token.sort == Sort::Keyword && matches!(&src[token.start..token.end], b"classdef" | b"endfunction")
        });
        let found = Blocks::pair(src, code, mates, whole);
        if found.ends && !whole { Blocks::pair(src, code, mates, true) } else { found }
    }

    fn pair(src: &[u8], code: &[Raw], mates: &[usize], ends: bool) -> Blocks {
        let mut found = Blocks { mates: mates.to_vec(), inside: Vec::with_capacity(code.len()), ends };
        let mut open: Vec<usize> = Vec::with_capacity(16);
        for (index, token) in code.iter().enumerate() {
            found.inside.push(open.last().copied());
            let word = &src[token.start..token.end];
            let around = open.last().map_or(&b""[..], |open| raw_text(src, code, *open));
            match token.sort {
                Sort::Word if is_members(src, code, mates, index, around) => open.push(index),
                Sort::Keyword => match opener(word) {
                    Some(openers) => {
                        let belongs = |of: &[u8]| if openers.is_empty() { of != b"do" } else { openers.contains(&of) };
                        // A block of a function ends in it.
                        let known = open.iter().rposition(|open| {
                            let of = raw_text(src, code, *open);
                            belongs(of) || of == b"function"
                        });
                        let known = known.filter(|known| {
                            let of = raw_text(src, code, open[*known]);
                            belongs(of) && (ends || of != b"function")
                        });
                        match known {
                            Some(known) => {
                                found.mates[index] = open[known];
                                open.truncate(known + 1);
                                if is_end(word) || word == b"until" {
                                    found.mates[open[known]] = index;
                                    open.pop();
                                }
                            }
                            None => found.ends |= is_end(word) && open.iter().any(|open| raw_text(src, code, *open) == b"function"),
                        }
                    }
                    None if matches!(word, b"break" | b"continue" | b"return" | b"global" | b"persistent") => {}
                    None => {
                        if word == b"function" && !ends {
                            open.clear();
                            found.inside[index] = None;
                        }
                        open.push(index);
                    }
                },
                _ => {}
            }
        }
        found
    }
}

/// True for the word that begins a block only where it stands: `methods` in a
/// class, `arguments` in a function.
fn is_members(src: &[u8], code: &[Raw], mates: &[usize], index: usize, around: &[u8]) -> bool {
    let word = raw_text(src, code, index);
    let matches_around = match around {
        b"classdef" => matches!(word, b"properties" | b"methods" | b"events" | b"enumeration"),
        b"function" => word == b"arguments",
        _ => false,
    };
    if !matches_around {
        return false;
    }
    let begins = index == 0 || code[index - 1].sort == Sort::Newline || matches!(raw_text(src, code, index - 1), b";" | b",");
    if !begins {
        return false;
    }
    let after = if raw_text(src, code, index + 1) == b"(" { mates[index + 1] } else { index };
    code.get(after + 1).is_none_or(|token| token.sort == Sort::Newline || raw_text(src, code, after + 1) == b";")
}

/// What the line that is read declares.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Head {
    Nothing,
    Function,
    Class,
    /// `global a b`
    Names,
    /// `a (1,1) double = 1`
    Field,
}

struct Cutter<'a> {
    src: &'a [u8],
    code: Vec<Raw>,
    blocks: Blocks,
    around: Vec<Bracket>,
    head: Head,
    last: Class,
    /// The last token ends a value, so an operator may follow.
    value: bool,
}

/// All tokens of `src`, one after the other and without gaps.
pub fn cut(src: &[u8]) -> Vec<Token> {
    let mut all = Vec::new();
    cut_into(src, &mut all);
    all
}

/// Fills `all` with all tokens of `src`, reusing its buffer across files.
pub fn cut_into(src: &[u8], all: &mut Vec<Token>) {
    let found = scan(src);
    let blocks = Blocks::find(src, &found.code, &found.mates);
    all.clear();
    all.reserve(found.code.len() + found.gaps.len());
    let mut cutter = Cutter { src, code: found.code, blocks, around: Vec::new(), head: Head::Nothing, last: Class::Newline, value: false };
    let (mut index, mut gaps) = (0, found.gaps.into_iter().peekable());
    while index < cutter.code.len() {
        let (class, count) = cutter.class(index);
        cutter.follow(class);
        let (start, end) = (cutter.code[index].start, cutter.code[index + count - 1].end);
        while let Some(gap) = gaps.next_if(|gap| gap.start < end) {
            // A comment in a declaration of many lines is part of that token.
            if gap.start < start {
                all.push(trivia(gap));
            }
        }
        all.push(Token { class, start, end });
        index += count;
    }
    all.extend(gaps.map(trivia));
}

fn trivia(gap: Raw) -> Token {
    let class = if gap.sort == Sort::Comment { Class::Comment } else { Class::Blank };
    Token { class, start: gap.start, end: gap.end }
}

impl<'a> Cutter<'a> {
    fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    fn is(&self, index: usize, sort: Sort) -> bool {
        self.code.get(index).is_some_and(|token| token.sort == sort)
    }

    /// Nothing but blanks is left in the line.
    fn is_last(&self, index: usize) -> bool {
        index >= self.code.len() || self.is(index, Sort::Newline) || matches!(self.text(index), b";" | b",")
    }

    /// The word that begins the block around this token.
    fn inside(&self, index: usize) -> &'a [u8] {
        self.blocks.inside[index].map_or(b"", |open| self.text(open))
    }

    fn begins(&self) -> bool {
        self.around.is_empty() && matches!(self.last, Class::Newline | Class::Semicolon | Class::Comma)
    }

    /// How many tokens `a.b.c` has.
    fn dotted(&self, index: usize) -> usize {
        let mut count = 1;
        while self.text(index + count) == b"." && self.is(index + count + 1, Sort::Word) {
            count += 2;
        }
        count
    }

    /// How many tokens stand before the end of the line, or before one of
    /// `marks`. What is in a bracket is skipped.
    fn rest(&self, index: usize, marks: &[&[u8]]) -> usize {
        let mut end = index;
        while end < self.code.len() && !self.is(end, Sort::Newline) && !marks.contains(&self.text(end)) {
            end = self.blocks.mates[end].max(end) + 1;
        }
        (end - index).max(1)
    }

    /// What the tokens from `index` on are, and how many of them are one.
    fn class(&mut self, index: usize) -> (Class, usize) {
        let named = matches!(self.inside(index), b"methods" | b"events" | b"enumeration");
        if named && self.begins() && matches!(self.code[index].sort, Sort::Word | Sort::Operator) && !self.is_last(index) {
            return (Class::Signature, self.rest(index, &[]));
        }
        if self.head == Head::Field && self.last == Class::Declared && self.around.is_empty() && !self.is_last(index) && self.text(index) != b"=" {
            return (Class::Attribute, self.rest(index, &[b"=", b";", b","]));
        }
        let class = match self.code[index].sort {
            Sort::Newline => Class::Newline,
            Sort::Space => Class::Space,
            Sort::Last | Sort::Number => Class::Constant,
            Sort::Text => Class::Text,
            Sort::Broken => Class::Broken,
            Sort::Argument => Class::Argument,
            Sort::Keyword => self.keyword(index),
            Sort::Word => return self.word(index),
            Sort::Operator => return self.operator(index),
            _ => Class::Other,
        };
        (class, 1)
    }

    fn keyword(&mut self, index: usize) -> Class {
        let word = self.text(index);
        match word {
            b"break" | b"continue" => Class::Jump,
            b"function" => {
                self.head = Head::Function;
                if self.blocks.ends { Class::Keyword } else { Class::Header }
            }
            b"classdef" => {
                self.head = Head::Class;
                Class::Keyword
            }
            b"global" | b"persistent" => {
                self.head = Head::Names;
                Class::Keyword
            }
            _ if opener(word).is_some() && self.blocks.mates[index] == index => Class::Other,
            _ => Class::Keyword,
        }
    }

    fn word(&mut self, index: usize) -> (Class, usize) {
        let after = self.text(index + 1);
        // A block of a class or of a function: its own word is around none.
        if self.begins() && self.is_opener(index) {
            return (Class::Members, 1);
        }
        if self.last == Class::Dot {
            return (Class::Name, 1);
        }
        match self.head {
            Head::Function if self.around.is_empty() && after == b"=" || self.around.last() == Some(&Bracket::Outputs) => return (Class::Declared, 1),
            Head::Function if self.around.is_empty() => return (Class::Routine, self.dotted(index)),
            Head::Class if matches!(self.last, Class::Keyword | Class::Attribute) => return (Class::Type, 1),
            Head::Class => return (Class::Base, self.dotted(index)),
            Head::Names if self.around.is_empty() && (self.value || matches!(self.last, Class::Keyword | Class::Declared)) => {
                return (Class::Declared, 1);
            }
            _ => {}
        }
        if self.begins() && matches!(self.inside(index), b"properties" | b"arguments") {
            self.head = Head::Field;
            return (Class::Declared, self.dotted(index));
        }
        let listed = matches!(self.last, Class::Comma | Class::Open(_));
        match self.around.last() {
            Some(Bracket::Params) if listed => return (Class::Declared, 1),
            Some(Bracket::Call) if listed && after == b"=" => return (Class::Key, 1),
            _ => {}
        }
        // `catch err`
        if self.last == Class::Keyword && index > 0 && self.text(index - 1) == b"catch" && self.is_last(index + 1) {
            return (Class::Declared, 1);
        }
        if self.is(index + 1, Sort::Argument) {
            return (Class::Command, 1);
        }
        let joined = |index: usize| self.code.get(index + 1).is_some_and(|next| next.start == self.code[index].end);
        if after == b"@" && self.is(index + 2, Sort::Word) && joined(index) && joined(index + 1) {
            return (Class::Inherited, 2 + self.dotted(index + 2));
        }
        (Class::Name, 1)
    }

    /// The word at `index` begins a block.
    fn is_opener(&self, index: usize) -> bool {
        self.blocks.mates[index] > index || is_members(self.src, &self.code, &self.blocks.mates, index, self.inside(index))
    }

    fn operator(&mut self, index: usize) -> (Class, usize) {
        let op = self.text(index);
        let mate = self.blocks.mates[index];
        let class = match op {
            b"(" | b"[" | b"{" | b")" | b"]" | b"}" if mate == index => Class::Other,
            b"(" if self.last == Class::Members || self.head == Head::Class && self.last == Class::Keyword => {
                return (Class::Attribute, mate - index + 1);
            }
            b"(" if matches!(self.last, Class::Routine | Class::Closure) => Class::Open(Bracket::Params),
            b"(" => Class::Open(if self.value { Bracket::Call } else { Bracket::Group }),
            b"{" => Class::Open(if self.value { Bracket::Element } else { Bracket::Cell }),
            b"[" if self.head == Head::Function && self.around.is_empty() && self.text(mate + 1) == b"=" => Class::Open(Bracket::Outputs),
            b"[" => Class::Open(Bracket::Matrix),
            b")" | b"]" | b"}" => self.around.last().map_or(Class::Other, |bracket| Class::Close(*bracket)),
            b"," => Class::Comma,
            b";" => Class::Semicolon,
            b"." if self.text(index + 1) == b"(" && self.blocks.mates[index + 1] > index + 1 => return (Class::Open(Bracket::Field), 2),
            b"." if self.is(index + 1, Sort::Word) => Class::Dot,
            b"@" if self.is(index + 1, Sort::Word) => return (Class::Handle, 1 + self.dotted(index + 1)),
            b"@" if self.text(index + 1) == b"(" => Class::Closure,
            b"'" | b".'" => Class::Postfix,
            b"++" | b"--" if self.value && (self.ends(index + 1) || level(self.text(index + 1)).is_some_and(|level| level != Level::Plus)) => Class::Postfix,
            b"=" if self.last == Class::Key || self.last == Class::Declared && self.around.last() == Some(&Bracket::Params) => Class::Pair,
            _ if op.ends_with(b"=") && level(op).is_none() => Class::Assign,
            b"<" | b"&" if self.head == Head::Class => Class::Inherits,
            b"~" | b"!" if !self.value && (self.ends(index + 1) || self.is(index + 1, Sort::Space)) => Class::Constant,
            b":" if !self.value => Class::Constant,
            b"+" | b"-" | b"++" | b"--" | b"~" | b"!" | b"?" if !self.value => Class::Prefix,
            _ if self.value => level(op).map_or(Class::Other, Class::Infix),
            _ => Class::Other,
        };
        (class, 1)
    }

    /// No value goes on with the token at `index`.
    fn ends(&self, index: usize) -> bool {
        self.is_last(index) || matches!(self.text(index), b")" | b"]" | b"}")
    }

    /// What `class` means for the next token.
    fn follow(&mut self, class: Class) {
        self.value = match class {
            Class::Name | Class::Constant | Class::Text | Class::Broken | Class::Handle | Class::Inherited | Class::Postfix => true,
            Class::Close(bracket) => !matches!(bracket, Bracket::Params | Bracket::Outputs),
            _ => false,
        };
        match class {
            Class::Open(bracket) => self.around.push(bracket),
            Class::Close(_) => drop(self.around.pop()),
            Class::Routine | Class::Newline => self.head = Head::Nothing,
            Class::Semicolon if self.around.is_empty() => self.head = Head::Nothing,
            _ => {}
        }
        self.last = class;
    }
}

#[cfg(test)]
mod tests {
    use super::{cut, Class};

    /// The tokens of `src` that `wanted` picks.
    fn only(src: &str, wanted: impl Fn(Class) -> bool) -> Vec<&str> {
        cut(src.as_bytes()).into_iter().filter(|token| wanted(token.class)).map(|token| &src[token.start..token.end]).collect()
    }

    /// The class of each token of `src` that is no blank.
    fn classes(src: &str) -> String {
        let shown = cut(src.as_bytes()).into_iter().filter(|token| !matches!(token.class, Class::Blank | Class::Comment));
        shown.map(|token| format!("{:?}", token.class)).collect::<Vec<String>>().join(" ")
    }

    #[test]
    fn the_tokens_cover_the_file() {
        let src = "classdef a < b % c\n properties (Access ... d\n = private) % e\n f (1,:) % g\n end\nend\n# h";
        let all = cut(src.as_bytes());
        assert_eq!((all[0].start, all[all.len() - 1].end), (0, src.len()));
        assert!(all.windows(2).all(|pair| pair[0].end == pair[1].start));
    }

    #[test]
    fn a_function_names_what_it_takes_and_returns() {
        let src = "function [a, varargout] = get.b (c = d (1), ~, varargin)\n  e = c;\nend\nfunction f\nend\nfunction g = h\nend";
        assert_eq!(only(src, |class| class == Class::Declared), ["a", "varargout", "c", "varargin", "g"]);
        assert_eq!(only(src, |class| class == Class::Routine), ["get.b", "f", "h"]);
        assert_eq!(only(src, |class| class == Class::Name), ["d", "e", "c"]);
    }

    #[test]
    fn a_function_without_an_end_goes_on_to_the_next() {
        let open = "function a\n if b\n end\nfunction c\n for d = 1\n endfor\n";
        assert_eq!(only(open, |class| class == Class::Header), ["function", "function"]);
        assert_eq!(only(open, |class| class == Class::Other), [""; 0]);
        let closed = "function a\n if b\n end\nend\nfunction c\nendfunction";
        assert_eq!(only(closed, |class| class == Class::Header), [""; 0]);
        assert_eq!(only("function a\nend\nend", |class| class == Class::Other), ["end"]);
    }

    #[test]
    fn an_equals_sign_names_an_argument_or_assigns() {
        assert_eq!(only("a (b, c = 1, d == 2); e = 3; f(g).h += 4;", |class| class == Class::Key), ["c"]);
        assert_eq!(only("a (b, c = 1); e = 3; f(g).h += 4;", |class| class == Class::Assign), ["=", "+="]);
    }

    #[test]
    fn a_bracket_after_a_value_belongs_to_it() {
        assert_eq!(classes("a (1)(:)'").split(' ').filter(|class| *class == "Open(Call)").count(), 2);
        assert_eq!(classes("a.(b){1}"), "Name Open(Field) Name Close(Field) Open(Element) Constant Close(Element)");
        assert_eq!(classes("[a (1)]"), "Open(Matrix) Name Space Open(Group) Constant Close(Group) Close(Matrix)");
        assert_eq!(classes("[~, a] = b;"), "Open(Matrix) Constant Comma Name Close(Matrix) Assign Name Semicolon");
    }

    #[test]
    fn a_class_declares_its_members() {
        let src = "classdef (Sealed) A < b.C & D\n properties (Access = private)\n  e = 1\n  f (1,1) double {mustBe(f, 2)} = 2 % g\n end\n \
                   methods (Static)\n  h (this, i)\n  function j\n   methods (1);\n  end\n end\n enumeration\n  k (1), l\n end\nend";
        assert_eq!(only(src, |class| class == Class::Attribute), ["(Sealed)", "(Access = private)", "(1,1) double {mustBe(f, 2)}", "(Static)"]);
        assert_eq!(only(src, |class| class == Class::Members), ["properties", "methods", "enumeration"]);
        assert_eq!(only(src, |class| matches!(class, Class::Type | Class::Base)), ["A", "b.C", "D"]);
        assert_eq!(only(src, |class| class == Class::Signature), ["h (this, i)", "k (1), l"]);
        assert_eq!(only(src, |class| class == Class::Declared), ["e", "f"]);
        let values = "classdef A\n properties\n  b = @(c, d) c * d;\n end\nend";
        assert_eq!(only(values, |class| matches!(class, Class::Declared | Class::Attribute)), ["b", "c", "d"]);
        assert_eq!(only("properties = 1; methods (2); events", |class| class == Class::Name), ["properties", "methods", "events"]);
    }

    #[test]
    fn arguments_may_be_declared_in_a_block() {
        let src = "function a (b, c)\n arguments\n  b (1,:) {mustBeText}\n  c.d string = \"e\"\n end\n arguments = b;\nend";
        assert_eq!(only(src, |class| class == Class::Attribute), ["(1,:) {mustBeText}", "string"]);
        assert_eq!(only(src, |class| class == Class::Declared), ["b", "c", "b", "c.d"]);
        assert_eq!(only(src, |class| class == Class::Members), ["arguments"]);
    }

    #[test]
    fn an_at_sign_names_a_function() {
        assert_eq!(classes("a = @b.c; d (@(e, ~) e + 1);").matches("Handle").count(), 1);
        assert_eq!(only("d (@(e, ~) e + 1)", |class| class == Class::Declared), ["e"]);
        assert_eq!(only("a@b.c (d)", |class| class == Class::Inherited), ["a@b.c"]);
    }

    #[test]
    fn a_function_may_be_called_end() {
        let src = "function r = end (a)\n r = a(end);\nend\nfunction end\nend";
        assert_eq!(only(src, |class| class == Class::Routine), ["end", "end"]);
        assert_eq!(only(src, |class| class == Class::Constant), ["end"]);
    }

    #[test]
    fn an_operator_may_follow_or_stand_before_a_value() {
        assert_eq!(classes("a++ < b; c ++ d; e ./= f; ++g;"), "Name Postfix Infix(Compare) Name Semicolon Name Infix(Plus) Name Semicolon Name Assign Name Semicolon Prefix Name Semicolon");
    }

    #[test]
    fn a_word_that_closes_nothing_is_other() {
        assert_eq!(only("if a\n endwhile\n end\n end\n else", |class| class == Class::Other), ["endwhile", "end", "else"]);
        assert_eq!(only("do\n a++;\nuntil a > 3\nglobal b c = 1, d", |class| class == Class::Other), [""; 0]);
    }

    #[test]
    fn do_and_until_work_as_matlab_identifiers() {
        assert_eq!(only("[dz; dn; dv; do]", |class| class == Class::Other), [""; 0]);
        assert_eq!(only("[dz; dn; dv; do]", |class| class == Class::Name), ["dz", "dn", "dv", "do"]);
        assert_eq!(only("do = 1; until = f(do); y = [do, until];", |class| class == Class::Other), [""; 0]);
        assert_eq!(only("do = 1; until = f(do);", |class| class == Class::Name), ["do", "until", "f", "do"]);
    }
}
