//! The marks inside a declaration: types, parameters, declarators and template
//! arguments.

use super::cpp::*;
use super::cpp_shape::{Place, Shaper};
use super::cpp_types::{is_specifier, Types};

impl<'a> Shaper<'a> {
    /// Marks the types in the template arguments of `from..to`, a name.
    pub fn name(&mut self, from: usize, to: usize) {
        let mut at = from;
        while at < to {
            if self.kind(at) == KW_OPERATOR {
                at = self.operator(at).max(at + 1);
                continue;
            }
            if self.kind(at) == ANGLE {
                self.template_arguments(at);
            }
            at = self.code.past(at);
        }
    }

    /// Marks the keywords, the macros and the name of a type.
    pub fn specifiers(&mut self, index: usize, types: Types) {
        let mut at = index;
        while at < types.end {
            if let Some((start, end)) = types.user.filter(|user| user.0 == at) {
                let mark = if self.is_scoped(start, end) { SCOPED } else { PLAIN };
                self.mark(start, mark);
                self.name(start, end);
                at = end;
                continue;
            }
            at = match self.kind(at) {
                KW_CLASS | KW_STRUCT | KW_UNION | KW_ENUM => self.class(at),
                IDENT if types.built_in && self.code.is_enum_macro(at) => {
                    self.mark(at, ENUM_MACRO);
                    self.arguments(at + 1);
                    let open = self.code.macro_end(at);
                    self.enum_body_marks(open);
                    self.code.past(open)
                }
                IDENT if types.built_in && self.code.is_interface(at) => {
                    self.mark(at, INTERFACE);
                    if self.kind(at + 1) == LPAREN {
                        self.arguments(at + 1);
                    }
                    self.class(at)
                }
                KW_ALIGNAS => {
                    self.arguments(at + 1);
                    self.code.past(at + 1)
                }
                KW_DECLTYPE | KW_TYPEOF => self.called_type(at),
                KW_EXPLICIT if self.kind(at + 1) == LPAREN => {
                    self.expression(at + 2, self.code.mate(at + 1));
                    self.code.past(at + 1)
                }
                KW_ATTRIBUTE | KW_DECLSPEC => self.code.past(at + 1),
                SCOPE => {
                    let end = self.code.name(at + 1);
                    self.name(at + 1, end);
                    end.max(at + 1)
                }
                IDENT => self.macro_use(at),
                _ => self.code.past(at),
            };
        }
    }

    /// Marks a macro inside a declaration and returns its end.
    pub fn macro_use(&mut self, index: usize) -> usize {
        self.mark(index, SPECIFIER);
        if self.kind(index + 1) == LPAREN {
            self.arguments(index + 1);
        }
        self.code.macro_end(index)
    }

    /// `decltype(x)`, `typeof(int)`: marks it and returns its end.
    pub fn called_type(&mut self, index: usize) -> usize {
        let open = index + 1;
        if self.kind(open) != LPAREN {
            return open;
        }
        let close = self.code.mate(open);
        if self.is_type(open + 1, close, self.kind(index) != KW_DECLTYPE) {
            self.mark(open + 1, TYPE);
            self.type_id(open + 1, close);
        } else {
            self.expression(open + 1, close);
        }
        close + 1
    }

    fn class(&mut self, index: usize) -> usize {
        let class = self.code.class(index);
        let (start, end) = class.name;
        let mut at = if self.kind(index) == IDENT { self.code.macro_end(index) } else { index + 1 };
        while at < start {
            at = match self.kind(at) {
                IDENT => self.macro_use(at),
                KW_ALIGNAS => {
                    self.arguments(at + 1);
                    self.code.past(at + 1)
                }
                _ => self.code.attribute(at).max(at + 1),
            };
        }
        if self.is_scoped(start, end) {
            self.mark(start, SCOPED);
        }
        self.name(start, end);
        let enumerates = self.kind(index) == KW_ENUM;
        let stop = class.body.unwrap_or(class.end);
        if let Some(colon) = class.colon {
            let mut at = colon + 1;
            while at < stop {
                let next = self.code.comma(at, stop);
                while matches!(self.kind(at), KW_PUBLIC | KW_PRIVATE | KW_PROTECTED | KW_VIRTUAL) {
                    at += 1;
                }
                self.type_id(at, next);
                at = next + 1;
            }
        }
        let Some(open) = class.body else { return class.end };
        let close = self.code.mate(open);
        if enumerates {
            self.enum_body_marks(open);
        } else {
            let name = if end > start { self.code.text(self.code.last_word(end)) } else { b"" };
            self.items(open + 1, close, Place::Class(name));
        }
        close + 1
    }

    /// Marks the enumerator initializers inside `enum_body` opening at `open`.
    fn enum_body_marks(&mut self, open: usize) {
        let close = self.code.mate(open);
        let mut at = open + 1;
        while at < close {
            let next = self.code.comma(at, close);
            if self.kind(at + 1) == LPAREN {
                self.arguments(at + 1);
            }
            let equals = self.code.find(at, next, |kind| kind == ASSIGN);
            // `OLD DEPRECATED = 3,`
            let mut word = self.code.macro_end(at);
            while word < equals {
                word = if self.kind(word) == IDENT { self.macro_use(word) } else { self.code.past(word) };
            }
            self.expression((equals + 1).min(next), next);
            at = next + 1;
        }
    }

    /// Marks a type and what follows it without a name.
    pub fn type_id(&mut self, from: usize, to: usize) {
        let types = self.code.types(from);
        self.specifiers(from, types);
        self.declarator(types.end, to, false);
    }

    /// Marks the pointers, the name and the brackets of a declarator in
    /// `from..to` and returns where it ends. `named` is false where only a type
    /// can stand.
    pub fn declarator(&mut self, from: usize, to: usize, named: bool) -> usize {
        let (mut at, mut placed) = (from, !named);
        // Nothing but pointers and macros has been read.
        let mut fresh = true;
        while at < to {
            let start = at;
            at = match self.kind(at) {
                STAR | AMP | ANDAND | KW_CONST | KW_VOLATILE | ELLIPSIS => at + 1,
                KW_ATTRIBUTE | KW_ALIGNAS => self.code.attribute(at).max(at + 1),
                KW_NOEXCEPT => self.noexcept(at),
                KW_OPERATOR => self.operator(at),
                TILDE => at + 2,
                IDENT | GLOBAL => {
                    if let Some(end) = self.code.member_pointer(at) {
                        self.mark(at, MEMBER_OF);
                        self.name(at, end);
                        at = end;
                        continue;
                    }
                    let end = self.code.declared(at);
                    if self.kind(at) == IDENT && (placed || end == at + 1 && matches!(self.kind(end), IDENT | STAR | GLOBAL)) {
                        at = self.macro_use(at);
                        continue;
                    } else {
                        if self.is_scoped(at, end) {
                            self.mark(at, SCOPED);
                        }
                        self.name(at, end);
                        end
                    }
                }
                // `(WINAPI *callback)(int)`: brackets before parameters hold a name.
                LPAREN if !(fresh && self.code.wraps(at)) && self.code.parameters(at, true) => {
                    self.parameters(at);
                    self.code.past(at)
                }
                LPAREN => {
                    let close = self.code.mate(at);
                    self.mark(at, INNER);
                    self.nested(|shaper| {
                        shaper.declarator(at + 1, close, true);
                    });
                    self.code.past(at)
                }
                LBRACKET if self.code.opens(at) => {
                    self.expression(at + 1, self.code.mate(at));
                    self.code.past(at)
                }
                ATTRIBUTE_OPEN => self.code.past(at),
                _ => return at,
            };
            fresh &= !matches!(self.kind(start), IDENT | GLOBAL | LPAREN | LBRACKET | TILDE | KW_OPERATOR);
            placed |= matches!(self.kind(at - 1), RPAREN | RBRACKET) || matches!(self.kind(start), IDENT | GLOBAL | TILDE | KW_OPERATOR) && self.kind(at - 1) != STAR;
        }
        at
    }

    /// Marks `a = 1, *b(c), d{e}` and returns where the list ends.
    pub fn declarators(&mut self, from: usize, to: usize, place: Place<'a>) -> usize {
        let mut at = from;
        loop {
            let name = self.code.pointers(at);
            let end = self.code.declared(name);
            if self.kind(name) == LBRACKET {
                self.mark(at, BINDING);
                at = self.code.past(name);
            } else if end > name
                && self.kind(name) != LPAREN
                && (self.constructed(end, place)
                    || self.kind(end) == LPAREN
                        && self.kind(self.code.past(end)) == ASSIGN
                        && !matches!(self.kind(self.code.past(end) + 1), KW_DEFAULT | KW_DELETE | NUMBER))
            {
                self.declarator(at, end, true);
                self.mark(end, CONSTRUCTED);
                self.arguments(end);
                at = self.code.past(end);
            } else {
                at = self.declarator(at, to, true);
            }
            at = self.tail(at);
            if self.kind(at) == KW_ASM {
                at = self.code.past(at + 1);
            }
            if self.kind(at) == COLON && self.kind(name) != LBRACKET {
                let end = self.code.find(at, to, |kind| matches!(kind, COMMA | SEMI | ASSIGN | LBRACE));
                self.expression(at + 1, end);
                at = end;
            }
            if self.kind(at) == ASSIGN {
                let end = self.code.find(at, to, |kind| matches!(kind, COMMA | SEMI | COLON) && kind != COLON);
                if self.kind(at + 1) != KW_DEFAULT && !(self.kind(at + 1) == KW_DELETE && end == at + 2) {
                    self.expression(at + 1, end);
                }
                at = end;
            } else if self.kind(at) == LBRACE {
                self.braces(at);
                at = self.code.past(at);
            }
            if self.kind(at) != COMMA || at >= to {
                return at;
            }
            at += 1;
        }
    }

    pub fn parameters(&mut self, open: usize) {
        self.nested(|shaper| {
            let (mut at, close) = (open + 1, shaper.code.mate(open));
            while at < close {
                let end = shaper.code.comma(at, close);
                shaper.parameter(at, end);
                at = end + 1;
            }
        });
    }

    fn parameter(&mut self, from: usize, to: usize) {
        let types = self.code.types(from);
        self.specifiers(from, types);
        let end = self.declarator(types.end, to, true);
        if self.kind(end) == ASSIGN && end < to {
            if self.is_type(end + 1, to, false) {
                return self.type_id(end + 1, to);
            }
            self.expression(end + 1, to);
        }
    }

    pub fn template_parameters(&mut self, open: usize) {
        let (mut at, close) = (open + 1, self.code.mate(open));
        while at < close {
            let end = self.code.comma(at, close);
            let mut key = at;
            if self.kind(at) == KW_TEMPLATE && self.kind(at + 1) == ANGLE {
                self.nested(|shaper| shaper.template_parameters(at + 1));
                key = self.code.past(at + 1);
            }
            let mut after = if self.kind(key + 1) == ELLIPSIS { key + 2 } else { key + 1 };
            if self.kind(after) == IDENT {
                after += 1;
            }
            if !matches!(self.kind(key), KW_TYPENAME | KW_CLASS) || (after < end && self.kind(after) != ASSIGN) {
                self.mark(at, VALUE);
                self.parameter(at, end);
                // `template <Range R = const Base>`
                let equals = self.code.find(at, end, |kind| kind == ASSIGN);
                if equals < end && self.is_type(equals + 1, end, false) {
                    self.mark(equals + 1, TYPE);
                }
            } else if after < end {
                self.type_id(after + 1, end);
            }
            at = end + 1;
        }
    }

    pub fn template_arguments(&mut self, open: usize) {
        self.nested(|shaper| {
            let (mut at, close) = (open + 1, shaper.code.mate(open));
            while at < close {
                let end = shaper.code.comma(at, close);
                let mut types = shaper.code.types(at);
                // `long accum`: a type that only some compilers know.
                if types.built_in && types.end + 1 == end && shaper.kind(types.end) == IDENT {
                    types.end = end;
                    shaper.mark(at, TYPE);
                    shaper.specifiers(at, types);
                } else if types.typed() && types.end <= end && shaper.code.abstract_end(types.end, true) == end {
                    shaper.mark(at, TYPE);
                    shaper.type_id(at, end);
                } else {
                    shaper.expression(at, end);
                }
                at = end + 1;
            }
        });
    }

    /// Marks what follows the parameters of a function and returns its end.
    pub fn tail(&mut self, index: usize) -> usize {
        let mut at = index;
        loop {
            at = match self.kind(at) {
                KW_NOEXCEPT => self.noexcept(at),
                KW_THROW if self.kind(at + 1) == LPAREN => {
                    self.parameters(at + 1);
                    self.code.past(at + 1)
                }
                KW_REQUIRES => self.requires(at, usize::MAX),
                IDENT => self.macro_use(at),
                ARROW => {
                    let types = self.code.types(at + 1);
                    if !types.typed() {
                        return at;
                    }
                    let end = self.code.abstract_end(types.end, true);
                    self.type_id(at + 1, end);
                    end
                }
                KW_CONST | KW_VOLATILE | KW_MUTABLE | KW_CONSTEXPR | KW_OVERRIDE | KW_FINAL | AMP | ANDAND => at + 1,
                _ if self.code.attribute(at) > at => self.code.attribute(at),
                _ => return at,
            }
        }
    }

    pub fn noexcept(&mut self, index: usize) -> usize {
        if self.kind(index + 1) != LPAREN {
            return index + 1;
        }
        self.expression(index + 2, self.code.mate(index + 1));
        self.code.past(index + 1)
    }

    /// Marks the name of an operator and returns its end.
    pub fn operator(&mut self, index: usize) -> usize {
        let end = self.code.operator(index);
        if is_specifier(self.kind(index + 1)) || matches!(self.kind(index + 1), IDENT | GLOBAL) {
            let types = self.code.types(index + 1);
            self.specifiers(index + 1, types);
        }
        end
    }

    /// Whether `from..to` is a type and no value. With `all`, a name is a type.
    pub fn is_type(&self, from: usize, to: usize, all: bool) -> bool {
        let types = self.code.types(from);
        if !types.typed() || types.end > to || self.code.abstract_end(types.end, all) != to {
            return false;
        }
        // `int(x)` and `int()` make a value, `void()` is the type of a function.
        let called = self.kind(types.end) == LPAREN && types.end < to;
        let made = called && self.kind(from) != KW_VOID && !self.code.parameters(types.end, false);
        let packed = self.kind(types.end) == ELLIPSIS && !types.specified;
        all || !made && !packed && (types.specified || types.end < to) && !(called && !types.specified)
    }
}
