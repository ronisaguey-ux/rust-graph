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

impl Blocks {
    /// Pairs the words of the blocks. If no function has an `end`, each goes on
    /// to the next one.
    fn find(src: &[u8], code: &[Raw], mates: &[usize]) -> Blocks {
        let text = |index: usize| code.get(index).map_or(&b""[..], |token| &src[token.start..token.end]);
        let whole = code.iter().any(|token| token.sort == Sort::Keyword && &src[token.start..token.end] == b"classdef");
        let found = Blocks::pair(&text, code, mates, whole);
        if found.ends && !whole { Blocks::pair(&text, code, mates, true) } else { found }
    }

    fn pair<'a>(text: &dyn Fn(usize) -> &'a [u8], code: &[Raw], mates: &[usize], ends: bool) -> Blocks {
        let mut found = Blocks { mates: mates.to_vec(), inside: Vec::with_capacity(code.len()), ends };
        let mut open: Vec<usize> = Vec::new();
        for (index, token) in code.iter().enumerate() {
            found.inside.push(open.last().copied());
            let word = text(index);
            let around = open.last().map_or(&b""[..], |open| text(*open));
            match token.sort {
                Sort::Word if is_members(text, code, mates, index, around) => open.push(index),
                Sort::Keyword => match opener(word) {
                    Some(openers) => {
                        let belongs = |of: &[u8]| if openers.is_empty() { of != b"do" } else { openers.contains(&of) };
                        // A block of a function ends in it.
                        let known = open.iter().rposition(|open| belongs(text(*open)) || text(*open) == b"function");
                        let known = known.filter(|known| belongs(text(open[*known])) && (ends || text(open[*known]) != b"function"));
                        match known {
                            Some(known) => {
                                found.mates[index] = open[known];
                                open.truncate(known + 1);
                                if is_end(word) || word == b"until" {
                                    found.mates[open[known]] = index;
                                    open.pop();
                                }
                            }
                            None => found.ends |= is_end(word) && open.iter().any(|open| text(*open) == b"function"),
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
fn is_members<'a>(text: &dyn Fn(usize) -> &'a [u8], code: &[Raw], mates: &[usize], index: usize, around: &[u8]) -> bool {
    let begins = index == 0 || code[index - 1].sort == Sort::Newline || matches!(text(index - 1), b";" | b",");
    let after = if text(index + 1) == b"(" { mates[index + 1] } else { index };
    let alone = code.get(after + 1).is_none_or(|token| token.sort == Sort::Newline || text(after + 1) == b";");
    begins
        && alone
        && match around {
            b"classdef" => matches!(text(index), b"properties" | b"methods" | b"events" | b"enumeration"),
            b"function" => text(index) == b"arguments",
            _ => false,
        }
}
