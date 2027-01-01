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
    let code = Brackets::new(src);
    let marks_cap = code.code.len() / 8;
    let mut shaper = Shaper { code, marks: Vec::with_capacity(marks_cap), depth: 0 };
    shaper.settle();
    let end = shaper.code.code.len();
    shaper.items(0, end, Place::Space);
    let Shaper { code: Brackets { code, gaps, .. }, mut marks, .. } = shaper;
    marks.sort_by_key(|&(index, _)| index);
    let total = code.len() + gaps.len() + marks.len();
    let (mut gaps, mut marks) = (gaps.into_iter().peekable(), marks.into_iter().peekable());
    let mut tokens = Vec::with_capacity(total);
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
            KW_ATTRIBUTE | KW_DECLSPEC
                if matches!(self.kind(self.code.attribute(index)), KW_NAMESPACE | KW_TEMPLATE | KW_USING)
                    || self.kind(self.code.attribute(index)) == KW_EXTERN
                        && matches!(self.kind(self.code.attribute(index) + 1), STR | KW_TEMPLATE) =>
            {
                self.code.attribute(index)
            }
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
                let open = if self.kind(next) == KW_CONSTEXPR {
                    next + 1
                } else if self.kind(next) == IDENT && self.kind(next + 1) == LPAREN {
                    // `if CONSTEXPR (ready) {`
                    self.mark(next, SPECIFIER);
                    next + 1
                } else {
                    next
                };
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
            // `using Pointer NODEBUG = T *;`
            let mut at = index + 2;
            while at < equals {
                at = if self.kind(at) == IDENT { self.macro_use(at) } else { self.code.past(at) };
            }
            self.type_id(equals + 1, end - 1);
        } else {
            self.name(index + 1, end);
            // `using ::tm IF_IT_EXISTS;`
            for at in index + 2..end {
                if self.kind(at) == IDENT && self.kind(at - 1) == IDENT {
                    self.mark(at, QUALIFIER);
                }
            }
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
            let block = if self.kind(at + 1) == LPAREN { self.code.past(at + 1) } else { at + 1 };
            if self.kind(at) == KW_REQUIRES && self.kind(block) != LBRACE {
                self.mark(at, NESTED);
                self.requires(at, end - 1);
            } else if self.kind(at) == LBRACE && arrow < end {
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

    /// Marks what follows the parameters of a function, up to the end of its
    /// body or its `;`.
    pub fn body(&mut self, index: usize, to: usize) -> usize {
        let mut at = self.tail(index);
        let tries = self.kind(at) == KW_TRY;
        at += usize::from(tries);
        if self.kind(at) == COLON {
            at += 1;
            while at < to {
                let end = self.code.name(at);
                self.name(at, end);
                match self.kind(end) {
                    LPAREN => self.arguments(end),
                    LBRACE => self.braces(end),
                    _ => return end,
                }
                at = self.code.past(end);
                if self.kind(at) == ELLIPSIS {
                    at += 1;
                }
                if self.kind(at) != COMMA {
                    break;
                }
                at += 1;
            }
        }
        if self.kind(at) != LBRACE {
            return self.semicolon(at, to);
        }
        self.items(at + 1, self.code.mate(at), Place::Block);
        at = self.code.past(at);
        while tries && self.kind(at) == KW_CATCH && self.kind(self.code.past(at + 1)) == LBRACE {
            self.parameters(at + 1);
            at = self.code.past(at + 1);
            self.items(at + 1, self.code.mate(at), Place::Block);
            at = self.code.past(at);
        }
        at
    }

    /// A declaration, a macro or an expression.
    fn general(&mut self, index: usize, to: usize, place: Place<'a>) -> usize {
        // `explicit Box(T *) -> Box<T>;`
        let guide = index + usize::from(self.kind(index) == KW_EXPLICIT);
        if self.kind(guide) == IDENT {
            let open = guide + 1;
            if place != Place::Block && self.kind(open) == LPAREN && self.kind(self.code.past(open)) == ARROW {
                self.mark(index, SPECIAL);
                self.parameters(open);
                let end = self.tail(self.code.past(open));
                return self.semicolon(end, to);
            }
        }
        // `METHOD(Close)(THIS) PURE;` in the members of a macro.
        if place == Place::Class(b"") && self.code.level(index) == 2 && self.kind(index + 1) == LPAREN && self.kind(self.code.past(index + 1)) == LPAREN {
            if let Some(end) = self.expands(index, to, place) {
                return end;
            }
        }
        if let Some(types) = self.declares(index, place) {
            return self.declaration(index, to, types, place);
        }
        if self.kind(index) == IDENT {
            if let Some(end) = self.expands(index, to, place) {
                return end;
            }
        }
        if place == Place::Block {
            return self.rest(index, to);
        }
        self.code.past(index)
    }

    /// Marks the macro at `index`, if it is an item of its own.
    fn expands(&mut self, index: usize, to: usize, place: Place<'a>) -> Option<usize> {
        let end = self.code.macro_end(index);
        let (called, next) = (end > index + 1, if end < to { self.kind(end) } else { EOF });
        let mark = match next {
            SEMI if called && place != Place::Block => MACRO_CALL,
            SEMI if called || place == Place::Block => return None,
            LBRACE if called || self.code.is_block(end) || !matches!(self.kind(self.code.past(end)), SEMI | COMMA | DOT | LPAREN) => BLOCK_MACRO,
            // `STDMETHOD_(int, Read)(int size) = 0;`
            LPAREN if called && place != Place::Block => match self.kind(self.code.tail(self.code.past(end))) {
                LBRACE => BLOCK_MACRO,
                SEMI | ASSIGN => MACRO_CALL,
                _ => return None,
            },
            LBRACE | COLON => return None,
            INCREMENT | DECREMENT if !called => return None,
            _ if !self.begins(end, to) => return None,
            _ if !called && place == Place::Space && self.declares(end, place).is_some() => QUALIFIER,
            _ => MACRO,
        };
        self.mark(index, mark);
        if called {
            self.arguments(index + 1);
        }
        Some(match mark {
            MACRO_CALL | BLOCK_MACRO if next == LPAREN => {
                self.parameters(end);
                self.body(self.code.past(end), to)
            }
            MACRO_CALL => end + 1,
            BLOCK_MACRO => {
                let members = place != Place::Block && self.code.holds_members(end, called);
                if members {
                    self.mark(end, MEMBERS);
                }
                self.items(end + 1, self.code.mate(end), if members { Place::Class(b"") } else { Place::Block });
                self.code.past(end)
            }
            _ => end,
        })
    }

    /// Whether an item can begin at `index`, where a macro ends.
    fn begins(&self, index: usize, to: usize) -> bool {
        let kind = self.kind(index);
        index >= to
            || is_specifier(kind)
            || self.code.attribute(index) > index
            || matches!(
                kind,
                IDENT | GLOBAL | SEMI | TILDE | KW_NAMESPACE | KW_USING | KW_TEMPLATE | KW_PUBLIC | KW_PRIVATE | KW_PROTECTED | KW_OPERATOR
                    | KW_IF | KW_ELSE | KW_FOR | KW_WHILE | KW_DO | KW_SWITCH | KW_CASE | KW_DEFAULT | KW_RETURN | KW_BREAK | KW_CONTINUE
                    | KW_GOTO | KW_TRY | KW_THROW | KW_STATIC_ASSERT | KW_ASM | KW_THIS | KW_DELETE | INCREMENT | DECREMENT
            )
    }

    /// The type of the declaration at `index`, if one is there.
    fn declares(&self, index: usize, place: Place<'a>) -> Option<Types> {
        let mut types = self.code.types(index);
        let block = place == Place::Block;
        if let Some((start, end)) = types.user {
            // `Foo(int)` and `Foo::Foo(int)`: the name is a constructor's.
            let own = match place {
                Place::Class(name) => end == start + 1 && self.code.text(start) == name,
                _ => self.code.constructs(start, end),
            };
            let special = self.kind(end) == SCOPE && matches!(self.kind(end + 1), TILDE | KW_OPERATOR);
            if (own && self.kind(end) == LPAREN) || (special && !block) {
                types.user = None;
                types.end = start;
                return Some(types);
            }
            // `HIDDEN Foo(int);` in the class `Foo`.
            let hidden = matches!(place, Place::Class(name) if self.text_is(end, name)) && self.kind(end + 1) == LPAREN && end == start + 1;
            if hidden {
                types.user = None;
                types.specified = true;
                types.end = end;
                return Some(types);
            }
        }
        let at = types.end;
        if !types.typed() {
            let special = matches!(self.kind(at), TILDE | KW_OPERATOR) && !block;
            return special.then_some(types);
        }
        let name = self.code.pointers(at);
        let end = self.code.declared(name);
        let after = self.kind(end);
        let named = end > name && matches!(self.kind(name), IDENT | GLOBAL | KW_OPERATOR | TILDE);
        // `BEGIN` before `EXPORT(name)` is no type: nothing ends that statement.
        let last = match after {
            LPAREN if block => self.kind(self.code.past(end)),
            LPAREN => match self.code.tail(self.code.past(self.code.header(end))) {
                tail if self.kind(tail) == ASSIGN
                    && !matches!(self.kind(tail + 1), KW_DEFAULT | KW_DELETE | NUMBER)
                    && self.code.level(self.code.last_word(end)) < 2 =>
                {
                    EOF
                }
                tail => self.kind(tail),
            },
            // `END_NAMESPACE BEGIN_NAMESPACE {`
            LBRACE if self.code.is_block(end) => EOF,
            after => after,
        };
        let ends = matches!(last, SEMI | ASSIGN | COMMA | LPAREN | LBRACE | LBRACKET | COLON | KW_ASM | KW_TRY)
            || after != LPAREN && self.code.tail(end) > end;
        let declares = match self.kind(at) {
            _ if named && at == name => ends,
            // `a && b;` is no declaration of a statement, `T &&b = c;` is one.
            _ if named && block && self.kind(at) == ANDAND => types.specified || after == ASSIGN,
            _ if named => ends && !(block && after == COMMA && !types.specified && self.kind(at) == STAR),
            // `int (*f)(int)`, `Foo (*table[])(int)`; `int(x)` converts.
            LPAREN => {
                let inner = self.code.pointers(at + 1);
                let pointer = inner > at + 1 && self.kind(at + 1) != KW_CONST
                    || matches!(self.kind(at + 1), IDENT) && self.kind(at + 2) == STAR
                    || self.code.member_pointer(at + 1).is_some();
                matches!(after, LPAREN | LBRACKET) && (pointer || !block && self.code.declared(inner) + 1 == end) || pointer && types.specified
            }
            LBRACKET => types.built_in,
            SEMI => types.specified || !block,
            COLON | COMMA => types.built_in,
            // The last class of a file may lack its `;`.
            EOF => types.built_in && self.kind(at - 1) == RBRACE,
            // `Stream *(*open)(int)`
            _ if self.kind(name) == LPAREN && name > at && self.code.points(name) => true,
            _ => self.kind(name) == LPAREN && types.specified && name > at || self.kind(name) == LBRACKET && types.built_in && name > at,
        };
        declares.then_some(types)
    }

    fn declaration(&mut self, index: usize, to: usize, types: Types, place: Place<'a>) -> usize {
        let name = self.code.pointers(types.end);
        let end = self.code.declared(name);
        let scoped = self.is_scoped(name, end);
        let open = self.code.header(end);
        let tail = if self.kind(open) == LPAREN { self.code.tail(self.code.past(open)) } else { end };
        let defines = tail > end && (matches!(self.kind(tail), LBRACE | KW_TRY) || !types.typed() && self.kind(tail) == COLON);
        let bare = !types.specified && !types.typed();
        let destroys = self.kind(name) == TILDE;
        let operates = self.kind(name) == KW_OPERATOR;
        let user = types.user.map(|(start, end)| self.is_scoped(start, end));
        let simple = scoped && end == name + 4 && self.kind(name + 2) == TILDE;
        let mark = match (defines, types.typed()) {
            (true, false) if bare && simple => SCOPED_DESTRUCTOR,
            (true, false) if bare && scoped => MEMBER,
            (true, false) if bare && operates => return self.conversion(index, to),
            (true, false) if bare => if destroys { DESTRUCTOR } else { CONSTRUCTOR },
            (true, false) if scoped => MEMBER_FUNCTION,
            (true, false) if destroys || operates => FUNCTION,
            (true, false) => SPECIFIED_CONSTRUCTOR,
            (true, true) if scoped => MEMBER_FUNCTION,
            (true, true) => match user {
                Some(_) if types.specified => USER_FUNCTION,
                Some(true) => SCOPED_FUNCTION,
                Some(false) => PLAIN_FUNCTION,
                None => FUNCTION,
            },
            (false, false) if bare && operates => return self.conversion(index, to),
            (false, false) if bare => if destroys { DESTRUCTOR_ONLY } else { SPECIAL },
            (false, false) => DECLARES,
            (false, true) => match user {
                Some(_) if types.specified => SPECIFIED,
                Some(_) if name == types.end && end == name + 1 && self.constructed(end, place) => CONSTRUCTS,
                // The type has a mark of its own.
                Some(_) => EOF,
                None if self.kind(types.end) == EOF => UNENDED,
                None => DECLARES,
            },
        };
        if mark != EOF {
            self.mark(index, mark);
        }
        self.specifiers(index, types);
        if defines {
            match mark {
                SCOPED_DESTRUCTOR => {}
                MEMBER_FUNCTION => {
                    self.declarator(types.end, name, true);
                    self.mark(name, OWNED);
                    self.name(name, end);
                }
                _ => {
                    self.declarator(types.end, open, true);
                }
            }
            self.parameters(open);
            return self.body(self.code.past(open), to);
        }
        let end = if mark == CONSTRUCTS {
            self.arguments(end);
            match self.code.past(end) {
                next if self.kind(next) == COMMA => self.declarators(next + 1, to, place),
                next => next,
            }
        } else {
            self.declarators(types.end, to, place)
        };
        if self.kind(end) == SEMI { end + 1 } else { end }
    }

    /// Whether the `(` at `open`, after a name that is declared, holds the
    /// arguments of a constructor.
    pub fn constructed(&self, open: usize, place: Place<'a>) -> bool {
        self.kind(open) == LPAREN && !self.code.parameters(open, place != Place::Block)
    }

    fn text_is(&self, index: usize, name: &[u8]) -> bool {
        self.kind(index) == IDENT && self.code.text(index) == name
    }

    pub fn is_scoped(&self, start: usize, end: usize) -> bool {
        (start..end).any(|at| matches!(self.kind(at), SCOPE | GLOBAL)) && {
            let mut at = start;
            loop {
                match self.kind(at) {
                    SCOPE => break true,
                    KW_OPERATOR => break false,
                    GLOBAL if at == start => break true,
                    _ if at >= end => break false,
                    _ => at = self.code.past(at),
                }
            }
        }
    }
}
