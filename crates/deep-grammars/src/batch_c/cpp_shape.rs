//! What each statement of a C++ file is, decided before the grammar runs.
//!
//! `Foo bar(baz);` declares, `foo(bar);` calls and `FOO(bar)` on a line of its
//! own is a macro, and no fixed number of tokens tells them apart. Here the
//! whole file is known and its brackets are paired, so each item is looked at
//! once and a mark without bytes is put before it. The grammar reads the marks
//! and never has to try one reading after another.

use super::cpp::*;
use super::cpp_brackets::Brackets;
use super::cpp_types::{is_basic, is_specifier, Types};
use crate::deep::syntax::{Kind, EOF};

/// Brackets inside brackets that are looked into. What is deeper stays as it is.
const DEPTH: u32 = 400;

/// What holds the items that are read.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place<'a> {
    /// A file, a namespace or a linkage block.
    Space,
    /// A class with this name.
    Class(&'a [u8]),
    /// Statements.
    Block,
}

pub(super) struct Shaper<'a> {
    pub code: Brackets<'a>,
    /// Each mark with the token it stands before.
    marks: Vec<(usize, Kind)>,
    depth: u32,
}

/// The tokens of `src` one after the other, without gaps, and the marks.
pub(super) fn shape(src: &[u8]) -> Vec<Token> {
    let mut shaper = Shaper { code: Brackets::new(src), marks: Vec::new(), depth: 0 };
    shaper.settle();
    let end = shaper.code.code.len();
    shaper.items(0, end, Place::Space);
    let Shaper { code: Brackets { code, gaps, .. }, mut marks, .. } = shaper;
    marks.sort_by_key(|&(index, _)| index);
    let (mut gaps, mut marks) = (gaps.into_iter().peekable(), marks.into_iter().peekable());
    let mut tokens = Vec::with_capacity(code.len() * 3);
    for (index, token) in code.iter().enumerate() {
        while let Some(gap) = gaps.next_if(|gap| gap.start < token.start) {
            tokens.push(Token { kind: gap.kind, end: gap.end });
        }
        while let Some((_, kind)) = marks.next_if(|&(at, _)| at == index) {
            tokens.push(Token { kind, end: token.start });
        }
        tokens.push(Token { kind: token.kind, end: token.end });
    }
    tokens.extend(gaps.map(|gap| Token { kind: gap.kind, end: gap.end }));
    tokens
}

impl<'a> Shaper<'a> {
    pub fn kind(&self, index: usize) -> Kind {
        self.code.kind(index)
    }

    pub fn mark(&mut self, index: usize, kind: Kind) {
        self.marks.push((index, kind));
    }

    /// Runs `read` one level deeper, unless that is too deep.
    pub fn nested(&mut self, read: impl FnOnce(&mut Self)) {
        if self.depth < DEPTH {
            self.depth += 1;
            read(self);
            self.depth -= 1;
        }
    }

    /// Tells the words and the `::` apart that depend on the token before them.
    fn settle(&mut self) {
        for index in 0..self.code.code.len() {
            let before = self.code.before(index);
            let kind = match self.kind(index) {
                SCOPE if !self.scopes(index) => GLOBAL,
                // `override` and `final` are names wherever they end no header.
                KW_OVERRIDE | KW_FINAL
                    if !matches!(
                        before,
                        RPAREN | KW_CONST | KW_NOEXCEPT | KW_OVERRIDE | KW_FINAL | AMP | ANDAND | IDENT | ANGLE_END | STAR | RBRACKET
                    ) && !is_basic(before) =>
                {
                    IDENT
                }
                _ => continue,
            };
            self.code.code[index].kind = kind;
        }
    }

    /// Whether what stands before the `::` at `index` is a scope.
    fn scopes(&self, index: usize) -> bool {
        match self.code.before(index) {
            IDENT => true,
            ANGLE_END => self.code.before(self.code.mate(index - 1)) != KW_TEMPLATE,
            RPAREN => matches!(self.code.before(self.code.mate(index - 1)), KW_DECLTYPE | KW_TYPEOF),
            _ => false,
        }
    }

    /// Marks the items or the statements of `from..to`.
    pub fn items(&mut self, from: usize, to: usize, place: Place<'a>) {
        self.nested(|shaper| {
            let mut index = from;
            while index < to {
                index = shaper.item(index, to, place).max(index + 1);
            }
        });
    }

    /// Marks one item and returns where the next begins. A statement that holds
    /// another ends at its header.
    fn item(&mut self, index: usize, to: usize, place: Place<'a>) -> usize {
        let next = index + 1;
        match self.kind(index) {
            SEMI | RBRACE | KW_DO | KW_ELSE | KW_TRY | KW_BREAK | KW_CONTINUE => next,
            LBRACE => {
                self.items(next, self.code.mate(index), place);
                self.code.past(index)
            }
            ATTRIBUTE_OPEN => self.code.past(index),
            KW_INLINE if self.kind(next) == KW_NAMESPACE => next,
            KW_NAMESPACE => self.namespace(index, to),
            KW_USING => self.using(index, to),
            KW_TEMPLATE if self.kind(next) == ANGLE => {
                self.template_parameters(next);
                let end = self.code.past(next);
                if self.kind(end) == KW_REQUIRES { self.requires(end, to) } else { end }
            }
            KW_TEMPLATE => next,
            KW_EXTERN if self.kind(next) == KW_TEMPLATE => next,
            KW_EXTENSION if !is_specifier(self.kind(next)) && self.kind(next) != IDENT => next,
            KW_EXTERN if self.kind(next) == STR => {
                if self.kind(next + 1) != LBRACE {
                    return next + 1;
                }
                self.items(next + 2, self.code.mate(next + 1), Place::Space);
                self.code.past(next + 1)
            }
            KW_PUBLIC | KW_PRIVATE | KW_PROTECTED => self.code.find(index, to, |kind| kind == COLON) + 1,
            KW_IF | KW_WHILE | KW_SWITCH => {
                let open = if self.kind(next) == KW_CONSTEXPR { next + 1 } else { next };
                self.condition(open);
                self.code.past(open)
            }
            KW_FOR => self.loop_header(index),
            KW_CATCH => {
                self.parameters(next);
                self.code.past(next)
            }
            KW_CASE => {
                let mut choices = 0;
                let mut end = next;
                while end < to && (self.kind(end) != COLON || choices > 0) {
                    match self.kind(end) {
                        QUESTION => choices += 1,
                        COLON => choices -= 1,
                        _ => {}
                    }
                    end = self.code.past(end);
                }
                self.expression(next, end.min(to));
                end + 1
            }
            KW_DEFAULT => next + 1,
            KW_RETURN | KW_GOTO | KW_STATIC_ASSERT => self.rest(next, to),
            KW_THROW => self.rest(next, to),
            KW_ASM => self.semicolon(index, to),
            KW_OPERATOR if place != Place::Block => self.conversion(index, to),
            IDENT if self.kind(next) == COLON => next + 1,
            _ => self.general(index, to, place),
        }
    }

    /// The end of the statement at `index`, with its `;`.
    fn semicolon(&self, index: usize, to: usize) -> usize {
        self.code.find(index, to, |kind| kind == SEMI) + 1
    }

    /// Marks the expression up to the `;`.
    fn rest(&mut self, index: usize, to: usize) -> usize {
        let end = self.semicolon(index, to);
        self.expression(index, end - 1);
        end
    }

    fn namespace(&mut self, index: usize, to: usize) -> usize {
        let end = self.code.find(index, to, |kind| matches!(kind, LBRACE | SEMI));
        let named = self.kind(index + 1) == IDENT;
        for at in index + 2..end {
            if named && self.kind(at) == IDENT && matches!(self.kind(at - 1), IDENT | RPAREN) {
                self.mark(at, SPECIFIER);
            }
        }
        if self.kind(end) == LBRACE {
            self.items(end + 1, self.code.mate(end), Place::Space);
        }
        self.code.past(end)
    }

    fn using(&mut self, index: usize, to: usize) -> usize {
        let end = self.semicolon(index, to);
        let equals = self.code.find(index, end, |kind| kind == ASSIGN);
        if equals < end {
            self.type_id(equals + 1, end - 1);
        } else {
            self.name(index + 1, end);
            // `using ns::LITERAL(_km);`
            let open = self.code.find(index, end, |kind| kind == LPAREN);
            if open < end {
                self.arguments(open);
            }
        }
        end
    }

    /// `requires A<T> && B<T>`: marks it and returns its end.
    pub fn requires(&mut self, index: usize, to: usize) -> usize {
        let mut at = index + 1;
        while at < to {
            if self.kind(at) == KW_REQUIRES {
                at = self.requirement(at);
            } else if self.kind(at) == LPAREN {
                self.expression(at + 1, self.code.mate(at));
                at = self.code.past(at);
            } else if self.kind(at) == BANG {
                at += 1;
                continue;
            } else {
                let end = self.code.name(at);
                self.name(at, end);
                at = end;
            }
            if !matches!(self.kind(at), ANDAND | OROR) {
                break;
            }
            at += 1;
        }
        at.max(index + 1)
    }

    /// `requires(T a) { a.b(); }`: marks it and returns its end.
    pub fn requirement(&mut self, index: usize) -> usize {
        let mut body = index + 1;
        if self.kind(body) == LPAREN {
            self.parameters(body);
            body = self.code.past(body);
        }
        if self.kind(body) != LBRACE {
            return body;
        }
        let (mut at, close) = (body + 1, self.code.mate(body));
        while at < close {
            let end = self.semicolon(at, close);
            let arrow = self.code.find(at, end, |kind| kind == ARROW);
            if self.kind(at) == LBRACE && arrow < end {
                self.expression(at, arrow);
                self.type_id(arrow + 1, end - 1);
            } else {
                self.expression(at, end - 1);
            }
            at = end;
        }
        close + 1
    }

    /// `operator bool() const`, which has no type before it.
    fn conversion(&mut self, index: usize, to: usize) -> usize {
        let open = self.operator(index);
        if self.kind(open) != LPAREN {
            return open;
        }
        self.parameters(open);
        self.body(self.code.past(open), to)
    }
}
