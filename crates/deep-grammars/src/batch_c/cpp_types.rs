//! How far the names, the types and the declarators of C++ reach: what
//! `cpp_shape` looks ahead with. Nothing here writes a mark, and every step
//! passes a bracket as a whole, so a look ahead costs no more than the header it
//! looks at.

use super::cpp::*;
use super::cpp_brackets::Brackets;
use crate::deep::syntax::{Kind, EOF};

/// What stands before the name that is declared.
#[derive(Clone, Copy, Default)]
pub(super) struct Types {
    /// Keywords, attributes or macros are part of it.
    pub specified: bool,
    /// One of them is a type: `int`, `auto`, `struct point`.
    pub built_in: bool,
    /// The name of a type.
    pub user: Option<(usize, usize)>,
    pub end: usize,
}

impl Types {
    pub fn typed(&self) -> bool {
        self.built_in || self.user.is_some()
    }
}

/// `class EXPORT Name<int> final : public Base { ... }`
#[derive(Clone, Copy)]
pub(super) struct Class {
    /// The name with its scope and its arguments, if it has one.
    pub name: (usize, usize),
    /// The `:` before the bases or before the type of an `enum`.
    pub colon: Option<usize>,
    pub body: Option<usize>,
    pub end: usize,
}

pub(super) fn is_basic(kind: Kind) -> bool {
    matches!(
        kind,
        KW_VOID | KW_CHAR | KW_SHORT | KW_INT | KW_LONG | KW_FLOAT | KW_DOUBLE | KW_SIGNED | KW_UNSIGNED | KW_BOOL
    )
}

fn is_storage(kind: Kind) -> bool {
    matches!(
        kind,
        KW_TYPEDEF | KW_EXTERN | KW_STATIC | KW_REGISTER | KW_INLINE | KW_MUTABLE | KW_CONSTEXPR | KW_VIRTUAL | KW_EXPLICIT
            | KW_FRIEND | KW_CONST | KW_VOLATILE | KW_THREAD_LOCAL | KW_EXTENSION
    )
}

/// The words a declaration may begin with.
pub(super) fn is_specifier(kind: Kind) -> bool {
    is_storage(kind)
        || is_basic(kind)
        || matches!(
            kind,
            KW_AUTO | KW_TYPENAME | KW_DECLTYPE | KW_TYPEOF | KW_CLASS | KW_STRUCT | KW_UNION | KW_ENUM | KW_ATTRIBUTE | KW_DECLSPEC
                | KW_ALIGNAS
        )
}

impl Brackets<'_> {
    /// The end of the name at `index`, with its scope and its template
    /// arguments, or `index` if no name is there.
    pub fn name(&self, index: usize) -> usize {
        let mut end = if self.kind(index) == GLOBAL { index + 1 } else { index };
        if self.kind(end) != IDENT {
            return index;
        }
        loop {
            end += 1;
            if self.kind(end) == ANGLE {
                end = self.past(end);
            }
            let next = if self.kind(end + 1) == KW_TEMPLATE { end + 2 } else { end + 1 };
            if self.kind(end) != SCOPE || self.kind(next) != IDENT {
                return end;
            }
            end = next;
        }
    }

    /// The last word of the name that ends at `end`, without its arguments.
    pub fn last_word(&self, end: usize) -> usize {
        let last = end - 1;
        if self.kind(last) == ANGLE_END { self.mate(last) - 1 } else { last }
    }

    /// Whether the name `Foo::Foo` between `start` and `end` is a constructor's.
    pub fn constructs(&self, start: usize, end: usize) -> bool {
        let last = self.last_word(end);
        last >= start + 2 && self.kind(last - 1) == SCOPE && self.text(self.last_word(last - 1)) == self.text(last)
    }

    /// The end of an operator's name, whose `operator` is at `index`.
    pub fn operator(&self, index: usize) -> usize {
        let next = index + 1;
        match self.kind(next) {
            LPAREN | LBRACKET => self.past(next),
            KW_NEW | KW_DELETE => if self.kind(next + 1) == LBRACKET { self.past(next + 1) } else { next + 1 },
            STR => if self.kind(next + 1) == IDENT { next + 2 } else { next + 1 },
            GT_JOINED => next + 2,
            kind if is_specifier(kind) || kind == IDENT || kind == GLOBAL => {
                let mut end = self.types(next).end;
                while matches!(self.kind(end), STAR | AMP | ANDAND | KW_CONST) {
                    end += 1;
                }
                end
            }
            _ => next + 1,
        }
    }

    /// The index after the attribute at `index`, or `index` if there is none.
    pub fn attribute(&self, index: usize) -> usize {
        match self.kind(index) {
            ATTRIBUTE_OPEN => self.past(index),
            KW_ATTRIBUTE | KW_DECLSPEC | KW_ALIGNAS if self.kind(index + 1) == LPAREN => self.past(index + 1),
            _ => index,
        }
    }

    /// The index after a macro, with or without arguments.
    pub fn macro_end(&self, index: usize) -> usize {
        if self.kind(index + 1) == LPAREN { self.past(index + 1) } else { index + 1 }
    }

    /// The class or the `enum` whose keyword is at `index`.
    pub fn class(&self, index: usize) -> Class {
        let mut at = index + 1;
        if matches!(self.kind(at), KW_CLASS | KW_STRUCT) {
            at += 1;
        }
        let mut name = (at, at);
        loop {
            let attribute = self.attribute(at);
            if attribute > at {
                at = attribute;
                continue;
            }
            let end = self.name(at);
            name = if end > at { (at, end) } else { (at.max(name.0), at.max(name.0)) };
            if end != at + 1 {
                break;
            }
            // `class EXPORT Name {`, where `struct point origin;` has no macro.
            let after = self.macro_end(at);
            let next = self.attribute(after);
            let rest = self.name(next);
            let heads = matches!(self.kind(rest), LBRACE | COLON | KW_FINAL | IDENT) && self.kind(rest + 1) != NUMBER;
            if rest == next || !heads || (self.kind(rest) == IDENT && self.name(rest) > rest && self.kind(self.name(rest)) == LPAREN) {
                break;
            }
            at = after;
        }
        let mut end = name.1;
        if self.kind(end) == KW_FINAL {
            end += 1;
        }
        let mut body = end;
        let colon = (self.kind(end) == COLON).then_some(end);
        while colon.is_some() && !matches!(self.kind(body), LBRACE | SEMI | EOF | RBRACE | RPAREN | NUMBER | ASSIGN) {
            body = self.past(body);
        }
        if self.kind(body) == LBRACE && self.opens(body) {
            return Class { name, colon, body: Some(body), end: self.past(body) };
        }
        // `enum E : int;` declares, and `struct s field : 3;` never gets here.
        if colon.is_some() && self.kind(index) == KW_ENUM {
            return Class { name, colon, body: None, end: body };
        }
        Class { name, colon: None, body: None, end }
    }

    /// The type at `index`: keywords, attributes, macros and one name.
    pub fn types(&self, index: usize) -> Types {
        let mut types = Types { end: index, ..Types::default() };
        loop {
            let at = types.end;
            let attribute = self.attribute(at);
            types.end = match self.kind(at) {
                _ if attribute > at => attribute,
                kind if is_basic(kind) || kind == KW_AUTO => {
                    if types.user.is_some() {
                        return types;
                    }
                    types.built_in = true;
                    at + 1
                }
                KW_EXPLICIT if self.kind(at + 1) == LPAREN => self.past(at + 1),
                kind if is_storage(kind) || kind == KW_TYPENAME => at + 1,
                KW_DECLTYPE | KW_TYPEOF if !types.typed() => {
                    types.built_in = true;
                    let mut end = self.past(at + 1);
                    while self.kind(end) == SCOPE && self.name(end + 1) > end + 1 {
                        end = self.name(end + 1);
                    }
                    end
                }
                KW_CLASS | KW_STRUCT | KW_UNION | KW_ENUM if !types.typed() => {
                    types.built_in = true;
                    self.class(at).end
                }
                // `typedef REMOVE_CONST(T) Plain;`: the macro makes the type.
                IDENT if !types.typed() && self.names_type(at) && matches!(self.kind(at.wrapping_sub(1)), KW_TYPEDEF | KW_CONST | KW_STATIC) => {
                    types.built_in = true;
                    self.macro_end(at)
                }
                IDENT | GLOBAL if !types.typed() || self.is_macro_type(at) => {
                    let end = self.name(at);
                    if end == at + 1 && self.is_macro(at) {
                        end
                    } else if types.typed() {
                        return types;
                    } else {
                        types.user = Some((at, end));
                        // What follows belongs to the name, not to the keywords.
                        let mut end = end;
                        while matches!(self.kind(end), KW_CONST | KW_VOLATILE) {
                            end += 1;
                        }
                        types.end = end;
                        if end == at {
                            return types;
                        }
                        continue;
                    }
                }
                _ => return types,
            };
            types.specified |= types.user.is_none();
        }
    }
}
