//! The marks inside expressions: casts, lambdas, `new`, and the arguments of
//! calls and of macros.

use super::cpp::*;
use super::cpp_shape::{Place, Shaper};
use super::cpp_types::is_basic;
use crate::deep::syntax::Kind;

/// The operators that stand between two values.
fn is_infix(kind: Kind) -> bool {
    matches!(
        kind,
        ASSIGN | EQ | NE | LT | LE | SPACESHIP | GT | GE | GT_JOINED | SHL | PLUS | MINUS | STAR | SLASH | PERCENT | AMP | ANDAND | PIPE
            | OROR | CARET | PLUS_EQ | MINUS_EQ | STAR_EQ | SLASH_EQ | PERCENT_EQ | AMP_EQ | PIPE_EQ | CARET_EQ | SHL_EQ | QUESTION
            | COLON | DOT | DOT_STAR | ARROW | ARROW_STAR | SCOPE
    )
}

/// The operators and words that stand before a value.
fn is_prefix(kind: Kind) -> bool {
    matches!(
        kind,
        PLUS | MINUS | STAR | AMP | ANDAND | BANG | TILDE | INCREMENT | DECREMENT | GLOBAL | KW_DELETE | KW_THROW | KW_AWAIT | KW_EXTENSION
            | KW_SIZEOF | KW_NEW
    )
}

impl<'a> Shaper<'a> {
    /// Marks the condition in the brackets at `open`, which may declare.
    pub fn condition(&mut self, open: usize) {
        if self.kind(open) != LPAREN {
            return;
        }
        let close = self.code.mate(open);
        if self.kind(open + 1) == LBRACE {
            return self.items(open + 2, self.code.mate(open + 1), Place::Block);
        }
        let mut at = open + 1;
        while at < close {
            let end = self.code.find(at, close, |kind| kind == SEMI);
            self.tested(at, end);
            at = end + 1;
        }
    }

    /// A declaration with a value, or an expression.
    fn tested(&mut self, from: usize, to: usize) {
        let types = self.code.types(from);
        let name = self.code.pointers(types.end);
        let end = if self.kind(name) == LBRACKET { self.code.past(name) } else { self.code.declared(name) };
        let valued = matches!(self.kind(end), ASSIGN | LBRACE) || self.kind(end) == LPAREN && self.kind(name) == IDENT && name == types.end;
        let sole = end == to && types.specified || self.kind(end) == COMMA && types.specified;
        if types.typed() && end > name && end <= to && (valued || sole) && self.kind(name) != LPAREN {
            if types.specified {
                self.mark(from, DECLARES);
            }
            self.specifiers(from, types);
            self.declarators(types.end, to, Place::Block);
        } else {
            self.expression(from, to);
        }
    }

    /// Marks the header of the `for` at `index` and returns its end.
    pub fn loop_header(&mut self, index: usize) -> usize {
        let open = index + 1;
        if self.kind(open) != LPAREN {
            return open;
        }
        let close = self.code.mate(open);
        let colon = self.code.find(open + 1, close, |kind| matches!(kind, COLON | SEMI | QUESTION));
        if self.kind(colon) == COLON && colon < close {
            self.mark(index, RANGE);
            let types = self.code.types(open + 1);
            self.specifiers(open + 1, types);
            let name = self.code.pointers(types.end);
            if self.kind(name) == LBRACKET {
                self.mark(types.end, BINDING);
            } else {
                self.declarator(types.end, colon, true);
            }
            self.expression(colon + 1, close);
        } else {
            self.condition(open);
        }
        close + 1
    }

    /// Marks the values in the braces at `open`.
    pub fn braces(&mut self, open: usize) {
        self.nested(|shaper| {
            let (mut at, close) = (open + 1, shaper.code.mate(open));
            while at < close {
                let end = shaper.code.comma(at, close);
                if shaper.kind(at) == LBRACKET && shaper.kind(shaper.code.past(at)) == ASSIGN {
                    shaper.expression(at + 1, shaper.code.mate(at));
                    at = shaper.code.past(at) + 1;
                }
                shaper.expression(at, end);
                at = end + 1;
            }
        });
    }

    /// Marks the arguments in the brackets at `open`.
    pub fn arguments(&mut self, open: usize) {
        self.nested(|shaper| {
            let (start, close) = (open + 1, shaper.code.mate(open));
            let mut at = start;
            while at < close {
                let end = shaper.code.comma(at, close);
                if !shaper.is_argument(at, end) {
                    return shaper.mark(start, RAW);
                }
                at = end + 1;
            }
            at = start;
            while at < close {
                let end = shaper.code.comma(at, close);
                if shaper.is_statements(at, end) {
                    shaper.mark(at, STATEMENTS);
                    shaper.items(at + 1, end - 1, Place::Block);
                } else if shaper.is_type(at, end, false) {
                    shaper.mark(at, TYPE);
                    shaper.type_id(at, end);
                } else {
                    shaper.expression(at, end);
                }
                at = end + 1;
            }
        });
    }

    /// `EXPECT_THROW({ run(); }, Error)`: whether an argument is a block.
    fn is_statements(&self, from: usize, to: usize) -> bool {
        self.kind(from) == LBRACE
            && self.code.past(from) == to
            && (self.code.find(from + 1, to - 1, |kind| kind == SEMI) < to - 1 || matches!(self.kind(from + 1), KW_IF | KW_FOR | KW_WHILE | KW_SWITCH))
    }

    /// Whether `from..to` can be read as a value or a type. Macros take any
    /// tokens: `(, )`, `(+, =)`, `(int x)`.
    fn is_argument(&self, from: usize, to: usize) -> bool {
        from < to && (self.is_statements(from, to) || self.is_type(from, to, false) || self.is_value(from, to))
    }

    fn is_value(&self, from: usize, to: usize) -> bool {
        let (mut at, mut operand) = (from, false);
        while at < to {
            let kind = self.kind(at);
            let next = self.code.past(at);
            (at, operand) = match kind {
                STR | IDENT if operand && self.kind(at - 1) == STR => (next, true),
                LPAREN if !operand => {
                    if self.cast(at).is_some() {
                        (next, false)
                    } else if self.kind(at + 1) == LBRACE || self.is_value(at + 1, next - 1) || self.is_list(at) {
                        (next, true)
                    } else {
                        return false;
                    }
                }
                LBRACKET if !operand => match self.lambda_body(at) {
                    Some(body) => (self.code.past(body), true),
                    None => return false,
                },
                LBRACE if !operand && at > from => return false,
                ELLIPSIS | LBRACE | LBRACKET | LPAREN | ANGLE => (next, true),
                INCREMENT | DECREMENT => (next, operand),
                KW_NEW if !operand => {
                    let start = if self.kind(next) == LPAREN { self.code.past(next) } else { next };
                    let types = self.code.types(start);
                    (self.code.abstract_end(types.end, false).max(next), true)
                }
                KW_DELETE if !operand && self.kind(next) == LBRACKET => (self.code.past(next), false),
                KW_SIZEOF if self.kind(next) == ELLIPSIS => (next + 1, true),
                KW_TYPENAME if !operand && self.code.name(next) > next => (self.code.name(next).max(next), true),
                KW_OPERATOR if !operand => (self.code.operator(at), true),
                KW_TEMPLATE if !operand => (next, false),
                KW_STATIC_CAST | KW_DYNAMIC_CAST | KW_REINTERPRET_CAST | KW_CONST_CAST if !operand => (self.code.past(next), false),
                _ if operand && is_infix(kind) => (next, false),
                _ if !operand && is_prefix(kind) => (next, false),
                IDENT | NUMBER | CHAR_LITERAL | STR | KW_THIS | KW_TRUE | KW_FALSE | KW_NULLPTR | KW_DECLTYPE | KW_TYPEOF | KW_NOEXCEPT
                | KW_AUTO | KW_REQUIRES
                    if !operand =>
                {
                    (next, true)
                }
                _ if is_basic(kind) && (!operand || is_basic(self.kind(at - 1))) => (next, true),
                _ => return false,
            };
        }
        operand
    }

    /// `(a, b)` in brackets of its own.
    fn is_list(&self, open: usize) -> bool {
        let (mut at, close) = (open + 1, self.code.mate(open));
        while at < close {
            let end = self.code.comma(at, close);
            if !self.is_value(at, end) {
                return false;
            }
            at = end + 1;
        }
        close > open + 1
    }

    /// The mark of the cast at `open`, if the brackets there are one.
    fn cast(&self, open: usize) -> Option<Kind> {
        let close = self.code.mate(open);
        // `(value<T> && ...)` folds a pack.
        if close == open || close == open + 1 || self.kind(close - 1) == ELLIPSIS {
            return None;
        }
        if self.is_type(open + 1, close, false) {
            return Some(CAST);
        }
        let next = self.kind(close + 1);
        let operand = matches!(
            next,
            IDENT | NUMBER | STR | CHAR_LITERAL | KW_TRUE | KW_FALSE | KW_NULLPTR | KW_THIS | KW_SIZEOF | KW_NEW | GLOBAL | KW_STATIC_CAST
                | KW_REINTERPRET_CAST | KW_CONST_CAST | KW_DYNAMIC_CAST
        );
        (operand && self.kind(open + 1) != KW_TYPENAME && self.code.name(open + 1) == close).then_some(USER_CAST)
    }

    /// The `{` of the function without a name whose captures are at `open`.
    fn lambda_body(&self, open: usize) -> Option<usize> {
        let mut at = self.code.past(open);
        if self.kind(at) == ANGLE {
            at = self.code.past(at);
        }
        if self.kind(at) == LPAREN {
            at = self.code.past(at);
        }
        at = self.code.tail(at);
        (self.kind(at) == LBRACE).then_some(at)
    }

    /// Marks a function without a name and returns its end.
    fn lambda(&mut self, open: usize) -> usize {
        let (mut at, close) = (open + 1, self.code.mate(open));
        while at < close {
            let end = self.code.comma(at, close);
            let start = self.code.find(at, end, |kind| matches!(kind, ASSIGN | LBRACE));
            if self.kind(start) == ASSIGN && start > at {
                self.expression((start + 1).min(end), end);
            }
            at = end + 1;
        }
        at = self.code.past(open);
        if self.kind(at) == ANGLE {
            self.template_parameters(at);
            at = self.code.past(at);
        }
        if self.kind(at) == LPAREN {
            self.parameters(at);
            at = self.code.past(at);
        }
        at = self.tail(at);
        if self.kind(at) == LBRACE {
            self.items(at + 1, self.code.mate(at), Place::Block);
            at = self.code.past(at);
        }
        at
    }

    /// `new (place) T[n](x)`: marks it up to its arguments and returns that.
    fn creation(&mut self, index: usize) -> usize {
        let mut at = index + 1;
        if self.kind(at) == LPAREN {
            let after = self.code.past(at);
            if self.code.types(after).typed() || self.kind(after) == LPAREN {
                self.arguments(at);
                at = after;
            }
        }
        if self.kind(at) == LPAREN {
            self.mark(at, CAST);
            self.type_id(at + 1, self.code.mate(at));
            return self.code.past(at);
        }
        let types = self.code.types(at);
        self.specifiers(at, types);
        at = types.end;
        while matches!(self.kind(at), STAR | KW_CONST) {
            at += 1;
        }
        at
    }

    /// Marks the values of `from..to`.
    pub fn expression(&mut self, from: usize, to: usize) {
        self.nested(|shaper| shaper.values(from, to));
    }

    fn values(&mut self, from: usize, to: usize) {
        let (mut at, mut operand) = (from, false);
        while at < to {
            let next = self.code.past(at);
            (at, operand) = match self.kind(at) {
                LPAREN if operand => {
                    self.arguments(at);
                    (next, true)
                }
                LPAREN => match self.cast(at) {
                    Some(mark) => {
                        self.mark(at, mark);
                        self.type_id(at + 1, next - 1);
                        (next, false)
                    }
                    None => {
                        self.condition(at);
                        (next, true)
                    }
                },
                LBRACKET if operand => {
                    self.expression(at + 1, next - 1);
                    (next, true)
                }
                LBRACKET => (self.lambda(at).max(next), true),
                LBRACE => {
                    self.braces(at);
                    (next, true)
                }
                ANGLE => {
                    if self.kind(next) == LPAREN {
                        self.mark(at, CALLED);
                    }
                    self.template_arguments(at);
                    (next, true)
                }
                KW_TYPENAME => {
                    let end = self.code.name(next);
                    let mark = if self.is_scoped(next, end) { SCOPED } else { PLAIN };
                    self.mark(next, mark);
                    self.name(next, end);
                    (end.max(next), true)
                }
                KW_DECLTYPE | KW_TYPEOF => (self.called_type(at), true),
                KW_STATIC_CAST | KW_DYNAMIC_CAST | KW_REINTERPRET_CAST | KW_CONST_CAST if self.kind(next) == ANGLE => {
                    self.type_id(next + 1, self.code.mate(next));
                    let open = self.code.past(next);
                    self.condition(open);
                    (self.code.past(open), true)
                }
                KW_SIZEOF if self.kind(next) == LPAREN && self.is_type(next + 1, self.code.mate(next), false) => {
                    self.mark(next, SIZED);
                    self.type_id(next + 1, self.code.mate(next));
                    (self.code.past(next), true)
                }
                KW_SIZEOF if self.kind(next) == ELLIPSIS => (next + 1, true),
                KW_NEW => {
                    let end = self.creation(at);
                    (end, true)
                }
                KW_DELETE if self.kind(next) == LBRACKET => (self.code.past(next), false),
                KW_NOEXCEPT => (self.noexcept(at), true),
                KW_OPERATOR => (self.operator(at), true),
                KW_REQUIRES => (self.requirement(at), true),
                KW_THROW => {
                    self.code.code[at].kind = THROW_VALUE;
                    (next, false)
                }
                ELLIPSIS if !operand => {
                    self.code.code[at].kind = FOLD;
                    (next, true)
                }
                TILDE if matches!(self.code.before(at), DOT | ARROW | SCOPE) => (next + 1, true),
                ELLIPSIS | INCREMENT | DECREMENT => (next, operand),
                IDENT | NUMBER | STR | CHAR_LITERAL | KW_THIS | KW_TRUE | KW_FALSE | KW_NULLPTR | KW_AUTO => (next, true),
                kind if is_basic(kind) => (next, true),
                _ => (next, false),
            };
        }
    }
}
