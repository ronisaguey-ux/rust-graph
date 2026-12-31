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
        let mut at = self.macro_end(index);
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
            let more = self.kind(rest) == LPAREN && self.kind(self.past(rest)) == IDENT;
            let heads = after > at + 1 || more || matches!(self.kind(rest), LBRACE | COLON | KW_FINAL | IDENT) && self.kind(rest + 1) != NUMBER;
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
                // `BEGIN_NAMESPACE [[nodiscard]] int f();`
                ATTRIBUTE_OPEN if types.user.is_some() => return types,
                _ if attribute > at => attribute,
                // `Incrementable auto step`
                KW_AUTO if types.user.is_some() => at + 1,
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
                // `inline DEPRECATED("...") int f();` or `SWIFT_CC(swift) void(...)`
                IDENT
                    if !types.typed()
                        && (types.specified || self.level(at) == 2 && self.same_line(self.macro_end(at) - 1, self.macro_end(at)))
                        && self.is_called_macro(at) =>
                {
                    self.macro_end(at)
                }
                // `void SWIFT_CC(swiftasync) fn(...)`
                IDENT if types.typed() && self.is_post_type_called_macro(at) => self.macro_end(at),
                // `PE_ENUM(uint16_t, Name) { ... };` or `typedef EH_FRAME_OPTIONS(u8, Name) { ... };`
                IDENT if !types.typed() && self.is_enum_macro(at) => {
                    types.built_in = true;
                    self.past(self.macro_end(at))
                }
                // `interface Shape : public Base {`
                IDENT if !types.typed() && self.is_interface(at) => {
                    types.built_in = true;
                    self.class(at).end
                }
                IDENT | GLOBAL if !types.typed() || self.is_macro_type(at) => {
                    let end = self.name(at);
                    if end == at + 1 && (types.typed() || self.is_macro(at)) {
                        end
                    } else if types.typed() {
                        return types;
                    } else {
                        types.user = Some((at, end));
                        // What follows belongs to the name, not to the keywords.
                        let mut end = end;
                        while matches!(self.kind(end), KW_CONST | KW_VOLATILE | KW_CONSTEXPR) {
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

    /// Whether the macro at `index` has arguments and declares, as in
    /// `typedef REMOVE_CONST(T) Plain;` and `static DEFINE_LOCK(lock);`.
    fn names_type(&self, index: usize) -> bool {
        let end = self.macro_end(index);
        let name = if self.kind(end) == STAR { end + 1 } else { end };
        let named = self.kind(name) == IDENT && matches!(self.kind(name + 1), SEMI | ASSIGN);
        end > index + 1 && (named || self.kind(end) == SEMI && self.kind(index.wrapping_sub(1)) == KW_STATIC)
    }

    /// Whether the word at `index` stands before a type: `EXPORT int`,
    /// `EXPORT Type name(`, but neither `Type name` nor `Type const`.
    fn is_macro(&self, index: usize) -> bool {
        let next = index + 1;
        match self.kind(next) {
            IDENT | GLOBAL => {
                let end = self.name(next);
                matches!(self.kind(end), IDENT | STAR | AMP | ANDAND | GLOBAL | KW_OPERATOR | KW_CONST)
                    || self.kind(end) == LPAREN && self.constructs(next, end)
                    || self.kind(end) == LPAREN && matches!(self.kind(end + 1), STAR | AMP | ANDAND) && self.wraps(end)
                    || self.kind(next) == IDENT && end == next + 1 && self.is_macro(next)
            }
            KW_CONST | KW_VOLATILE => {
                let end = self.name(next + 1);
                is_basic(self.kind(next + 1))
                    || matches!(self.kind(next + 1), KW_TYPENAME | KW_CLASS | KW_STRUCT | KW_UNION | KW_ENUM | KW_AUTO | KW_DECLTYPE)
                    || end > next + 1 && matches!(self.kind(end), IDENT | STAR | AMP | ANDAND)
            }
            // `Size constexpr limit = 3;`, `JobPriority static fn(...)`: the word is the type itself.
            KW_CONSTEXPR | KW_STATIC | KW_INLINE => {
                let name = next + 1;
                !(self.kind(name) == IDENT
                    && (matches!(self.kind(name + 1), ASSIGN | SEMI | COMMA | LBRACKET)
                        || self.kind(name + 1) == LPAREN && self.level(index) < 2))
            }
            kind => is_specifier(kind) && kind != KW_ATTRIBUTE && kind != KW_ALIGNAS,
        }
    }

    /// Whether the tokens at `left` and `right` sit on the same source line.
    fn same_line(&self, left: usize, right: usize) -> bool {
        match (self.code.get(left), self.code.get(right)) {
            (Some(a), Some(b)) if a.end <= b.start => !self.src[a.end..b.start].contains(&b'\n'),
            _ => false,
        }
    }

    /// Whether a macro with arguments stands among specifiers at `index`.
    fn is_called_macro(&self, index: usize) -> bool {
        let end = self.macro_end(index);
        let name = self.name(end);
        end > index + 2
            && (is_specifier(self.kind(end)) && !matches!(self.kind(end), KW_ATTRIBUTE | KW_ALIGNAS)
                || name > end
                    && (matches!(self.kind(name), IDENT | STAR | AMP | ANDAND | GLOBAL | KW_OPERATOR)
                        || self.kind(name) == LPAREN && self.level(index) == 2 && self.parameters(name, true)))
    }

    /// Whether a calling-convention macro `MACRO(arg)` stands between a return
    /// type and the declarator it qualifies: `void SWIFT_CC(swift) fn(...)`.
    fn is_post_type_called_macro(&self, index: usize) -> bool {
        let end = self.macro_end(index);
        if end <= index + 2 || self.level(index) < 2 || self.parameters(index + 1, false) {
            return false;
        }
        let ptr = self.pointers(end);
        if !matches!(self.kind(ptr), IDENT | GLOBAL | KW_OPERATOR | TILDE) {
            return false;
        }
        let decl = self.declared(ptr);
        decl > ptr && matches!(self.kind(decl), LPAREN | SEMI | ASSIGN | COMMA | LBRACE | LBRACKET)
    }

    /// Whether the macro at `index` heads an enum body: `PE_ENUM(u16, Name) { A = 1, }`.
    pub fn is_enum_macro(&self, index: usize) -> bool {
        let brace = self.macro_end(index);
        brace > index + 1
            && self.kind(brace) == LBRACE
            && self.opens(brace)
            && self.holds_enumerators(brace)
    }

    /// Whether the braces at `open` hold comma-separated enumerators and no `;`.
    pub fn holds_enumerators(&self, open: usize) -> bool {
        let close = self.mate(open);
        if self.is_block(open) || open + 1 >= close {
            return false;
        }
        let mut at = open + 1;
        while at < close {
            if self.kind(at) != IDENT {
                return false;
            }
            let next = self.comma(at, close);
            let mut cur = self.macro_end(at);
            while cur < next && !matches!(self.kind(cur), ASSIGN) {
                cur = if self.kind(cur) == IDENT { self.macro_end(cur) } else { self.attribute(cur).max(cur + 1) };
                if cur > next {
                    return false;
                }
            }
            if cur < next && self.kind(cur) != ASSIGN {
                return false;
            }
            at = next + 1;
        }
        true
    }

    /// Whether the macro at `index` stands for `struct`:
    /// `MIDL_INTERFACE("...") Shape : public Base {`.
    pub fn is_interface(&self, index: usize) -> bool {
        let start = self.macro_end(index);
        let end = self.name(start);
        self.kind(index) == IDENT
            && self.kind(start) == IDENT
            && match self.kind(end) {
                COLON if matches!(self.kind(end + 1), KW_PUBLIC | KW_PRIVATE | KW_PROTECTED | KW_VIRTUAL) => {
                    self.kind(self.find(end, end + 64, |kind| matches!(kind, LBRACE | SEMI))) == LBRACE
                }
                // `interface Shape { int area(); };`, where `Shape shape{1};` has a value.
                LBRACE => self.kind(self.past(end)) == SEMI && self.is_block(end),
                _ => false,
            }
    }

    /// Whether the braces at `open` hold statements rather than values.
    pub fn is_block(&self, open: usize) -> bool {
        let close = self.mate(open);
        self.kind(open) == LBRACE && self.find(open + 1, close, |kind| kind == SEMI) < close
    }

    /// Whether two words are side by side in the brackets at `open`: `(int fd)`.
    fn holds_two_words(&self, open: usize) -> bool {
        let word = |at: usize| self.kind(at) == IDENT || is_basic(self.kind(at));
        (open + 1..self.mate(open)).any(|at| word(at) && word(self.pointers(at + 1)))
    }

    /// Whether the block at `open`, which a macro heads, holds declarations and
    /// no statements: `BEGIN_NAMESPACE {`, `DECLARE_INTERFACE(Shape) {`.
    pub fn holds_members(&self, open: usize, called: bool) -> bool {
        let (mut at, close, mut starts, mut found) = (open + 1, self.mate(open), true, false);
        while at < close {
            let kind = self.kind(at);
            if starts {
                let calls = kind == IDENT && self.kind(at + 1) == LPAREN;
                let values = calls.then(|| self.past(at + 1)).filter(|&next| self.kind(next) == LPAREN);
                // `CALL(run)(fd, size);` declares nothing.
                let declares = values.is_some_and(|next| self.kind(self.past(next)) != SEMI || self.holds_two_words(next));
                match kind {
                    KW_PUBLIC | KW_PRIVATE | KW_PROTECTED | KW_VIRTUAL | KW_TEMPLATE | KW_NAMESPACE => return true,
                    KW_IF | KW_FOR | KW_WHILE | KW_SWITCH | KW_DO | KW_RETURN => return false,
                    _ if declares => return true,
                    _ if calls => return false,
                    _ => found = true,
                }
            }
            starts = matches!(kind, SEMI | COLON | LBRACE);
            at = self.past(at);
        }
        found && !called
    }

    /// Whether the brackets at `open` are followed by the parameters or the
    /// length of what is declared in them: `(*name)(int)`.
    pub fn wraps(&self, open: usize) -> bool {
        matches!(self.kind(self.past(open)), LPAREN | LBRACKET) && self.past(open) > open + 2
    }

    /// Whether the brackets at `open` hold a pointer to a function: `(*name)(int)`.
    pub fn points(&self, open: usize) -> bool {
        self.wraps(open)
            && self.kind(self.past(open)) == LPAREN
            && (self.kind(open + 1) == STAR
                || self.kind(open + 1) == IDENT && self.kind(open + 2) == STAR
                || self.member_pointer(open + 1).is_some())
    }

    /// Whether the word at `index`, after a type, is a macro before a name.
    fn is_macro_type(&self, index: usize) -> bool {
        self.kind(index) == IDENT
            && match self.kind(index + 1) {
                IDENT => {
                    let (word, next) = (self.level(index), self.level(index + 1));
                    let sure = || self.kind(index + 2) == LPAREN && self.parameters(index + 2, false);
                    word > next || (word > 0 || next == 0) && self.kind(index + 2) == IDENT || word == next && sure()
                }
                STAR | AMP => self.level(index) == 2,
                kind => matches!(kind, KW_OPERATOR | KW_INLINE | KW_STATIC | KW_CONST | KW_CONSTEXPR),
            }
    }

    /// How much the word at `index` looks like a macro: `WINAPI` more than
    /// `__cdecl`, and that more than `name`.
    pub fn level(&self, index: usize) -> u8 {
        let text = self.text(index);
        match text {
            _ if text.len() > 1 && !text.iter().any(u8::is_ascii_lowercase) => 2,
            [b'_', b'_', ..] => 1,
            _ => 0,
        }
    }

    /// The end of what follows a type without naming anything: `*const &`, `(*)[3]`,
    /// `(int, char)`.
    pub fn abstract_end(&self, index: usize, all: bool) -> usize {
        let mut at = index;
        loop {
            at = match self.kind(at) {
                STAR | AMP | ANDAND | KW_CONST | KW_VOLATILE | ELLIPSIS => at + 1,
                KW_NOEXCEPT => self.macro_end(at),
                LBRACKET if self.opens(at) => self.past(at),
                LPAREN if self.opens(at) && (matches!(self.kind(at + 1), STAR | AMP | ANDAND) || self.kind(at + 1) == IDENT && self.kind(at + 2) == STAR && self.kind(self.past(at)) == LPAREN || self.member_pointer(at + 1).is_some() || self.parameters(at, all)) => self.past(at),
                IDENT | GLOBAL => match self.member_pointer(at) {
                    Some(end) => end,
                    None => return at,
                },
                _ => return at,
            }
        }
    }

    /// The end of `Class::*`, if that stands at `index`.
    pub fn member_pointer(&self, index: usize) -> Option<usize> {
        let end = self.name(index);
        (end > index && self.kind(end) == SCOPE && self.kind(end + 1) == STAR).then_some(end + 2)
    }

    /// Where the pointers at `index` end and the name after them begins.
    pub fn pointers(&self, index: usize) -> usize {
        let mut at = index;
        loop {
            at = match self.kind(at) {
                STAR | AMP | ANDAND | KW_CONST | KW_VOLATILE | ELLIPSIS => at + 1,
                KW_ATTRIBUTE => self.attribute(at).max(at + 1),
                IDENT | GLOBAL => match self.member_pointer(at) {
                    Some(end) => end,
                    // `void *EXPORT name(`
                    None if self.kind(at) == IDENT && at > index && matches!(self.kind(at + 1), IDENT | GLOBAL) => at + 1,
                    None => return at,
                },
                _ => return at,
            }
        }
    }

    /// The end of the name that is declared at `index`, after its pointers:
    /// `Foo::bar`, `operator+`, `~Foo`, `(*name)`.
    pub fn declared(&self, index: usize) -> usize {
        match self.kind(index) {
            KW_OPERATOR => self.operator(index),
            TILDE => index + 2,
            LPAREN => self.past(index),
            _ => {
                let end = self.name(index);
                match self.kind(end + 1) {
                    _ if end == index || self.kind(end) != SCOPE => end,
                    KW_OPERATOR => self.operator(end + 1),
                    TILDE => end + 3,
                    _ => end,
                }
            }
        }
    }

    /// Whether the brackets at `open` hold parameters rather than arguments.
    /// With `all`, names that could be either are parameters.
    pub fn parameters(&self, open: usize, all: bool) -> bool {
        let (mut at, close, mut sure) = (open + 1, self.mate(open), all);
        if at == close {
            return all;
        }
        while at < close {
            let end = self.comma(at, close);
            match self.parameter(at, end) {
                None => return false,
                Some(certain) => sure |= certain,
            }
            at = end + 1;
        }
        sure
    }

    /// Whether `start..end` declares a parameter, and if it can be nothing else.
    fn parameter(&self, start: usize, end: usize) -> Option<bool> {
        if self.kind(start) == ELLIPSIS && start + 1 == end {
            return Some(true);
        }
        let types = self.types(start);
        if !types.typed() || types.end > end {
            return None;
        }
        let mut at = self.pointers(types.end);
        let named = matches!(self.kind(at), IDENT | LPAREN) && at < end;
        if named {
            if self.kind(at) == LPAREN && !self.parameter_brackets(at) {
                return None;
            }
            at = self.declared(at);
        }
        at = self.abstract_end(at, true);
        while at < end && self.kind(at) == IDENT || self.attribute(at) > at {
            at = self.attribute(at).max(self.macro_end(at).min(end));
        }
        // `a * b` multiplies as well, `f(a)` calls and `a[i]` takes an element;
        // `a b` does none of it.
        let call = named && self.kind(types.end) == LPAREN || matches!(self.kind(types.end), ELLIPSIS | LBRACKET);
        let product = named && types.end + 1 < end && self.kind(types.end) != IDENT;
        let certain = types.specified && !(call && types.user.is_none()) || types.end < end && !product && !call;
        (at == end || self.kind(at) == ASSIGN).then_some(certain)
    }

    /// Whether the brackets at `open` after a type hold a declarator or the
    /// parameters of a function type: `(*cb)(int)` and `(int, char)` do,
    /// `(d.x)` does not.
    fn parameter_brackets(&self, open: usize) -> bool {
        self.declarator_bracket(open) || self.parameters(open, true)
    }

    /// Whether the brackets at `open` hold the declarator of a parameter:
    /// `(x)`, `(*f)`, `(*f[3])`, `(WINAPI *f)`. Expressions such as `(d.x)`
    /// are no declarator.
    fn declarator_bracket(&self, open: usize) -> bool {
        let (mut at, close) = (open + 1, self.mate(open));
        if at >= close {
            return at == close;
        }
        // `(WINAPI *cb)`: macro specifiers before the pointers.
        while self.kind(at) == IDENT && matches!(self.kind(at + 1), STAR | AMP | ANDAND | IDENT | GLOBAL | KW_CONST | KW_VOLATILE) {
            at = self.macro_end(at);
        }
        at = self.pointers(at);
        if at < close {
            at = match self.kind(at) {
                LPAREN if self.opens(at) => {
                    if !self.declarator_bracket(at) {
                        return false;
                    }
                    self.past(at)
                }
                KW_OPERATOR => self.operator(at),
                TILDE => at + 2,
                IDENT | GLOBAL => {
                    let end = self.declared(at);
                    if end <= at {
                        return false;
                    }
                    end
                }
                _ => return false,
            };
        }
        loop {
            if at >= close {
                return at == close;
            }
            at = match self.kind(at) {
                LBRACKET if self.opens(at) => self.past(at),
                LPAREN if self.opens(at) => {
                    if !self.parameters(at, true) {
                        return false;
                    }
                    self.past(at)
                }
                KW_CONST | KW_CONSTEXPR | KW_VOLATILE | AMP | ANDAND | ELLIPSIS => at + 1,
                KW_NOEXCEPT => self.macro_end(at),
                _ if self.attribute(at) > at => self.attribute(at),
                _ => return false,
            };
        }
    }

    /// The next `,` from `index` that is in no bracket, or the end of the list.
    pub fn comma(&self, index: usize, limit: usize) -> usize {
        self.find(index, limit, |kind| kind == COMMA)
    }

    /// The first token outside brackets that `stops`, or `limit`.
    pub fn find(&self, index: usize, limit: usize, stops: impl Fn(Kind) -> bool) -> usize {
        let mut at = index;
        while at < limit && !stops(self.kind(at)) {
            at = self.past(at);
        }
        at.min(limit)
    }

    /// The last brackets after the name of a function, which are the second
    /// ones in `LITERAL(_km)(double length)`.
    pub fn header(&self, open: usize) -> usize {
        let mut open = open;
        while self.kind(open) == LPAREN && self.kind(self.past(open)) == LPAREN {
            open = self.past(open);
        }
        open
    }

    /// The end of `requires A<T> && (B || C)`, whose `requires` is at `index`.
    fn constraint(&self, index: usize) -> usize {
        let mut at = index + 1;
        loop {
            while self.kind(at) == BANG {
                at += 1;
            }
            let end = match self.kind(at) {
                KW_REQUIRES => {
                    let body = if self.kind(at + 1) == LPAREN { self.past(at + 1) } else { at + 1 };
                    if self.kind(body) == LBRACE { self.past(body) } else { body }
                }
                LPAREN => self.past(at),
                _ => self.name(at),
            };
            if end == at || !matches!(self.kind(end), ANDAND | OROR) {
                return end;
            }
            at = end + 1;
        }
    }

    /// The end of what may follow the parameters of a function.
    pub fn tail(&self, index: usize) -> usize {
        let mut at = index;
        loop {
            let attribute = self.attribute(at);
            at = match self.kind(at) {
                _ if attribute > at => attribute,
                KW_CONST | KW_VOLATILE | KW_MUTABLE | KW_CONSTEXPR | KW_OVERRIDE | KW_FINAL | AMP | ANDAND => at + 1,
                KW_NOEXCEPT | KW_THROW | IDENT => self.macro_end(at),
                KW_REQUIRES => self.constraint(at),
                ARROW => {
                    let types = self.types(at + 1);
                    if !types.typed() {
                        return at;
                    }
                    self.abstract_end(types.end, true)
                }
                _ => return at,
            }
        }
    }
}
