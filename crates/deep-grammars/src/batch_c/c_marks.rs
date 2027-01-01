//! What a word of a C file stands for, judged by the tokens around it.
//!
//! `c_shape` reads the tokens and pairs their brackets. `Shaper::run` then goes
//! over them once and collects the marks and the annotations `c_shape` names.

use super::c::*;
use crate::deep::syntax::{Kind, EOF};

/// A token that is neither blank nor a comment nor a directive.
#[derive(Clone, Copy)]
pub(super) struct Code {
    pub kind: Kind,
    /// Its index among all tokens.
    pub index: usize,
    /// It is the first of its line.
    pub opens_line: bool,
    /// A directive is between it and the token before it.
    pub after_directive: bool,
    /// How much it looks like a macro, from 0 to 3.
    pub level: u8,
}

/// What a pair of braces holds.
#[derive(Clone, Copy, PartialEq)]
enum Area {
    File,
    Block,
    Members,
    /// Enumerators and initializers.
    Values,
}

/// Looks at each word once and decides what it stands for.
pub(super) struct Shaper {
    code: Vec<Code>,
    /// The bracket that belongs to each bracket; any other token has itself.
    mates: Vec<usize>,
    /// `(token, mark)` in the order of the tokens.
    pub marks: Vec<(usize, Kind)>,
    /// The tokens that only annotate.
    pub annotations: Vec<usize>,
    /// The words that `declaration` has already judged.
    judged: Vec<bool>,
    /// The braces of the bodies that a macro heads.
    bodies: Vec<usize>,
}

/// What a word of a declaration is, before the name is known.
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Specifier,
    Type,
    Word,
    /// A word with arguments, or with parameters.
    Called,
    Pointer,
}

/// A part of a declaration and the tokens it covers.
type Span = (Part, usize, usize);

fn is_type_word(kind: Kind) -> bool {
    matches!(
        kind,
        KW_VOID | KW_CHAR | KW_SHORT | KW_INT | KW_LONG | KW_FLOAT | KW_DOUBLE | KW_SIGNED | KW_UNSIGNED | KW_BOOL
            | KW_STRUCT | KW_UNION | KW_ENUM
    )
}

fn is_specifier(kind: Kind) -> bool {
    matches!(kind, KW_CONST | KW_VOLATILE | KW_STATIC | KW_EXTERN | KW_INLINE | KW_REGISTER | KW_TYPEDEF)
}

/// A keyword that begins a statement and nothing else.
fn is_control(kind: Kind) -> bool {
    matches!(
        kind,
        KW_IF | KW_FOR | KW_WHILE | KW_DO | KW_SWITCH | KW_RETURN | KW_GOTO | KW_BREAK | KW_CONTINUE | KW_CASE | KW_DEFAULT
    )
}

fn is_word(kind: Kind) -> bool {
    kind == IDENT || is_type_word(kind) || is_specifier(kind) || is_control(kind)
}

impl Shaper {
    pub fn new(code: Vec<Code>, mates: Vec<usize>) -> Self {
        let judged = vec![false; code.len()];
        Shaper { code, mates, marks: Vec::new(), annotations: Vec::new(), judged, bodies: Vec::new() }
    }

    /// Where the token at `at` is among all tokens.
    pub fn index(&self, at: usize) -> usize {
        self.code[at].index
    }

    fn kind(&self, at: usize) -> Kind {
        self.code.get(at).map_or(EOF, |token| token.kind)
    }

    /// The kind of the token `back` places before `at`.
    fn before(&self, at: usize, back: usize) -> Kind {
        at.checked_sub(back).map_or(EOF, |at| self.kind(at))
    }

    fn opens_line(&self, at: usize) -> bool {
        self.code.get(at).is_none_or(|token| token.opens_line)
    }

    /// What comes after the word at `at` and its arguments.
    fn past(&self, at: usize) -> usize {
        if self.kind(at + 1) == LPAREN && self.mates[at + 1] > at + 1 { self.mates[at + 1] + 1 } else { at + 1 }
    }

    /// What comes after the pointers at `at`.
    fn past_pointers(&self, mut at: usize) -> usize {
        while matches!(self.kind(at), STAR | KW_CONST | KW_VOLATILE | KW_RESTRICT) {
            at += 1;
        }
        at
    }

    fn level(&self, at: usize) -> u8 {
        self.code.get(at).map_or(0, |token| token.level)
    }

    /// Marks the word at `at`, once.
    fn mark(&mut self, at: usize, mark: Kind) {
        if !std::mem::replace(&mut self.judged[at], true) {
            self.marks.push((at, mark));
        }
    }

    /// The words and pointers from `at` on, and what comes after them.
    fn parts(&self, mut at: usize, end: usize) -> (Vec<Span>, usize) {
        let mut parts = Vec::new();
        while at < end && parts.len() < 32 {
            let past = self.past(at);
            let (part, next) = match self.kind(at) {
                KW_STRUCT | KW_UNION | KW_ENUM => {
                    let mut next = at + 1;
                    while matches!(self.kind(next), KW_ATTRIBUTE | KW_DECLSPEC) {
                        next = self.past(next);
                    }
                    let body = if self.kind(next) == IDENT { self.past(next) } else { next };
                    (Part::Type, if self.kind(body) == LBRACE { self.mates[body] + 1 } else { body })
                }
                KW_ATTRIBUTE | KW_DECLSPEC | KW_ALIGNAS => (Part::Specifier, past),
                KW_TYPEOF => (Part::Type, past),
                KW_ATOMIC if past > at + 1 => (Part::Type, past),
                KW_ATOMIC | KW_EXTENSION | KW_NORETURN | KW_THREAD_LOCAL | KW_RESTRICT => (Part::Specifier, at + 1),
                KW_COMPLEX | KW_IMAGINARY => (Part::Type, at + 1),
                STAR | CARET | AMP => (Part::Pointer, at + 1),
                IDENT => (if past > at + 1 { Part::Called } else { Part::Word }, past),
                kind if is_type_word(kind) => (Part::Type, at + 1),
                kind if is_specifier(kind) => (Part::Specifier, at + 1),
                _ => break,
            };
            if next <= at || next > end {
                break;
            }
            parts.push((part, at, next));
            at = next;
        }
        (parts, at)
    }

    /// Whether the parentheses at `open` may hold parameters.
    fn holds_parameters(&self, open: usize) -> bool {
        let close = self.mates[open];
        let first = self.kind(open + 1);
        if first == KW_SIZEOF {
            return false;
        }
        first == RPAREN
            || matches!((first, self.kind(close - 1)), (ELLIPSIS, _) | (IDENT, ELLIPSIS))
            || is_type_word(first)
            || is_specifier(first)
            || (open + 1..close).any(|at| match (self.kind(at), self.before(at, 1)) {
                (IDENT, LPAREN | COMMA) => match self.kind(at + 1) {
                    IDENT | KW_CONST | KW_VOLATILE => true,
                    STAR => matches!(self.kind(self.past_pointers(at + 1)), IDENT | COMMA | RPAREN),
                    // `(signature_t &data)` in a part of a header that is for C++.
                    AMP => self.kind(at + 2) == IDENT && matches!(self.kind(at + 3), COMMA | RPAREN),
                    _ => false,
                },
                (kind, LPAREN | COMMA) => is_type_word(kind) || is_specifier(kind),
                _ => false,
            })
    }

    /// Whether the parentheses at `open` hold what no parameter list does:
    /// `OPTIONS(flags, uint32_t, NONE = 0)`, `NAME(read, (int fd), (fd))`.
    fn holds_values(&self, open: usize) -> bool {
        let mut at = open + 1;
        while at < self.mates[open] {
            match self.kind(at) {
                STR | NUMBER | ASSIGN => return true,
                LPAREN if matches!(self.before(at, 1), LPAREN | COMMA) => return true,
                _ => at = self.mates[at].max(at) + 1,
            }
        }
        false
    }

    /// Whether the braces at `open`, which a call heads, hold members:
    /// `METHOD(Close)(THIS) PURE;` is no statement, unless a statement is by it.
    fn holds_members(&self, open: usize) -> bool {
        let (mut at, mut found) = (open + 1, false);
        while at < self.mates[open] {
            if self.kind(at) == ASSIGN || is_control(self.kind(at)) {
                return false;
            }
            if (self.begins(at) || self.opens_line(at)) && self.kind(at) == IDENT {
                let next = self.past(at);
                found |= next > at + 1 && self.kind(next) == LPAREN;
            }
            at = self.mates[at].max(at) + 1;
        }
        found
    }

    /// Judges the words of the declaration at `at`: which is the name, which
    /// the type, and which are macros that stand among them.
    fn declaration(&mut self, at: usize, strict: bool) {
        let (all, end) = self.parts(at, self.code.len());
        if !strict && self.kind(end) == SEMI && self.is_old_function(&all, end) {
            return;
        }
        // `END_DECLS` and other macros alone at the end of the file.
        if !strict && self.kind(end) == EOF && all.iter().all(|part| matches!(part.0, Part::Word | Part::Called) && self.opens_line(part.1)) {
            for part in &all {
                self.mark(part.1, STATEMENT_MACRO);
                self.declares(part.1 + 1);
            }
            return;
        }
        if let ([(Part::Word, start, _)], SEMI, false) = (&all[..], self.kind(end), strict) {
            return self.mark(*start, STATEMENT_MACRO);
        }
        if let ([(Part::Called, start, _)], SEMI, true) = (&all[..], self.kind(end), strict) {
            if let Some(first) = self.first_member(start + 1) {
                self.mark(*start, GROUP);
                self.marks.push((first, MEMBERS));
                return;
            }
            // `Point(int x, int y);`
            if self.kind(start + 2) != RPAREN && self.holds_parameters(start + 1) {
                self.mark(*start, PARAMETERS);
                self.parameters(start + 1);
            }
            return;
        }
        let mut parts = &all[..];
        // `HEADER_FIELDS`, and a member on the next line.
        while let ([(Part::Word, start, _), (part, next, _), _, ..], true) = (parts, strict) {
            if self.level(*start) != 2 || !self.opens_line(*start) || !self.opens_line(*next) || *part == Part::Called {
                break;
            }
            self.judged[*start] = true;
            parts = &parts[1..];
        }
        // `BEGIN_DECLS`, and `ENUM(color, RED = 1);` on a line below.
        let alone = parts.iter().take_while(|part| part.0 == Part::Word && self.level(part.1) == 2 && self.opens_line(part.1)).count();
        if let Some(&(Part::Called, next, _)) = parts.get(alone).filter(|_| !strict) {
            if self.opens_line(next) && self.holds_values(next + 1) {
                for part in &parts[..alone] {
                    self.mark(part.1, STATEMENT_MACRO);
                }
                parts = &parts[alone..];
            }
        }
        // `TYPEDEFS(font)`, and `INTERFACE(font, base) {` on the next line.
        if self.kind(end) == LBRACE && parts.len() > 1 && parts.iter().all(|part| part.0 == Part::Called && self.opens_line(part.1)) && self.holds_members(end) {
            for part in &parts[..parts.len() - 1] {
                self.mark(part.1, STATEMENT_MACRO);
            }
            parts = &parts[parts.len() - 1..];
        }
        // `TYPEDEFS(font)` lines, and `int size;` or `RESULT(int) draw(font *f);` below.
        let lines = parts.iter().take_while(|part| part.0 == Part::Called && self.opens_line(part.1) && self.opens_line(part.2)).count();
        let returns = matches!(&parts[lines..], [(Part::Called, _, next), (Part::Called, ..)] if !self.opens_line(*next));
        if !strict && lines < parts.len() && (lines > 1 || lines == 1 && returns) {
            for part in &parts[..lines] {
                self.mark(part.1, STATEMENT_MACRO);
            }
            parts = &parts[lines..];
        }
        // `AVAILABLE(10.6) int run(void);`: an item of its own.
        while let [(Part::Called, start, next), rest @ ..] = parts {
            let declares = rest.iter().position(|part| part.0 != Part::Called).is_some_and(|first| {
                matches!(rest[first].0, Part::Word | Part::Type | Part::Specifier) && first + 1 < rest.len()
            });
            if !declares || self.kind(*next) == LPAREN {
                break;
            }
            self.mark(*start, STATEMENT_MACRO);
            self.declares(start + 1);
            parts = rest;
        }
        // `BEGIN_INTERFACE`, and `METHOD(Close)(THIS) PURE;` on the next line.
        if let ([(first, start, _), (Part::Called, next, _)], LPAREN) = (parts, self.kind(end)) {
            let alone = *first == Part::Called || *first == Part::Word && self.level(*start) == 2;
            if alone && self.opens_line(*start) && self.opens_line(*next) {
                self.mark(*start, STATEMENT_MACRO);
                parts = &parts[1..];
            }
        }
        // `MATHCALL(modf, (double x)) NONNULL((2));`
        if let ([(Part::Called, start, _), rest @ ..], SEMI, false) = (parts, self.kind(end), strict) {
            let annotates = |part: &Span| match part.0 {
                Part::Word => !self.opens_line(part.1) || rest.len() == 1 && self.level(part.1) == 1,
                Part::Called => !self.opens_line(part.1) && !self.holds_parameters(part.1 + 1),
                _ => false,
            };
            if rest.iter().all(annotates) {
                self.judged[*start] = true;
                self.declares(start + 1);
                for part in rest {
                    self.mark(part.1, QUALIFIER);
                }
                return;
            }
        }
        if parts.is_empty() || self.aggregate(parts, end) {
            return;
        }
        let ends = self.kind(end);
        let called = |part: &Span| part.0 == Part::Called;
        // `METHOD(Close)(THIS) PURE;`, `static T NAME(run)(int n) {`
        if let (Some(&(Part::Called, start, next)), LPAREN) = (parts.last(), ends) {
            if self.names(start + 1) {
                self.mark(start, NAMING);
                self.parameters(next);
                self.settle(parts, Some(parts.len() - 1), strict);
                self.define(self.mates[next] + 1);
            } else if let [.., before, _] = parts {
                // `void CALL (*run)(int);`
                let typed = parts.iter().any(|part| part.0 == Part::Type);
                if typed || before.0 == Part::Word && self.level(before.1) < self.level(start) {
                    self.annotations.push(start);
                }
            }
            return;
        }
        if parts.len() < 2 {
            return;
        }
        let mut function = (1..parts.len())
            .filter(|&index| called(&parts[index]) && self.holds_parameters(parts[index].1 + 1))
            .min_by_key(|&index| self.level(parts[index].1));
        // `int run OF((void));`: the macro keeps or drops the parameters.
        let kept = function.filter(|&index| {
            let open = parts[index].1 + 1;
            index > 1 && parts[index - 1].0 == Part::Word && self.kind(open + 1) == LPAREN && self.mates[open + 1] + 1 == self.mates[open]
        });
        if let Some(index) = kept {
            for part in parts[index..].iter().filter(|part| matches!(part.0, Part::Word | Part::Called)) {
                self.mark(part.1, QUALIFIER);
            }
            return self.settle(parts, Some(index - 1), strict);
        }
        // `double NAME(state)[32];`
        let words = parts.iter().filter(|part| part.0 == Part::Word).count();
        let typed = parts.iter().any(|part| part.0 == Part::Type);
        // `void run(count_t);`, `double *NAME(state) = &initial;`
        let last = parts[parts.len() - 1];
        if function.is_none() && words == usize::from(!typed) && called(&last) && (strict || typed || matches!(ends, ASSIGN | LBRACKET)) {
            function = Some(parts.len() - 1);
        }
        let sized = (ends == LBRACKET && last.0 == Part::Word).then_some(parts.len() - 1);
        // `API const HIDDEN TYPE NAME = { 1 };`: no word is plainer than a macro.
        let valued = ends == ASSIGN && words > 2 && last.0 == Part::Word && parts.iter().all(|part| part.0 != Part::Word || self.level(part.1) > 0);
        if valued {
            self.judged[last.1] = true;
        }
        let sized = sized.or(valued.then_some(parts.len() - 1));
        // `extern weak hidden void (*const init)(void);`: the declarator's name
        // sits inside `(*...)`, so non-type words before `(` are qualifiers.
        let parenthesized_pointer = function.is_none() && ends == LPAREN && !self.names(end);
        let name = if parenthesized_pointer {
            None
        } else {
            function
                .or(sized)
                .or_else(|| parts.iter().rposition(|part| part.0 == Part::Word && self.level(part.1) < 2))
                .or_else(|| parts.iter().rposition(|part| part.0 == Part::Word))
        };
        self.settle(parts, name, strict);
        if let Some(index) = function {
            let (at, end) = (parts[index].1, parts[index].2);
            let area = if strict { Area::Members } else { Area::File };
            if !self.holds_parameters(at + 1) && (strict || matches!(ends, ASSIGN | LBRACKET)) || (at + 2..end).any(|at| self.kind(at) == LPAREN && self.is_prototype_argument(at, area)) {
                self.mark(at, NAMING);
                return;
            }
            let inner = self.kind(at + 2) == IDENT && self.kind(at + 3) == LPAREN && self.mates[at + 3] + 2 == end;
            // `char *read(OVERLOADED(char *, , buffer))` has one parameter.
            if inner && !(at + 4..end).any(|at| self.kind(at) == COMMA && self.kind(at + 1) == COMMA) {
                // `int NOTHROW(run(int n)) {`
                self.mark(at, NAMING);
                self.mark(at + 2, PARAMETERS);
                self.parameters(at + 3);
            } else {
                self.parameters(at + 1);
            }
            self.define(end);
        }
    }

    /// `int add(a, b)`, `int a;`, `int b;`, `{ … }`: the parameters have their
    /// types below, and the first of them ends at `end`.
    fn is_old_function(&self, parts: &[Span], end: usize) -> bool {
        let named = parts.windows(2).any(|pair| {
            let (called, next) = (pair[0], pair[1]);
            called.0 == Part::Called
                && self.opens_line(next.1)
                && matches!(next.0, Part::Specifier | Part::Type | Part::Word)
                && (called.1 + 2..called.2 - 1).all(|at| matches!(self.kind(at), IDENT | COMMA))
                && called.1 + 3 < called.2
        });
        let brace = |at: &usize| matches!(self.kind(*at), LBRACE | RBRACE | EOF);
        named && (end..end + 128).find(brace).is_some_and(|at| self.kind(at) == LBRACE && self.before(at, 1) == SEMI)
    }

    /// Whether the arguments at `open` make a name: `METHOD(void *, Lock)(…)`
    /// and not `T (*run)(…)`.
    fn names(&self, open: usize) -> bool {
        let last = self.mates[open];
        let mut at = open + 1;
        while at < last && self.kind(at) != COMMA {
            at = self.mates[at].max(at) + 1;
        }
        at < last || !matches!(self.kind(open + 1), STAR | LPAREN | CARET) && self.kind(open + 2) != STAR
    }

    /// The first of the members in the parentheses at `open`, after the commas.
    fn first_member(&self, open: usize) -> Option<usize> {
        let (mut first, mut at) = (None, open + 1);
        while at < self.mates[open] {
            match self.kind(at) {
                SEMI => return first,
                kind if first.is_none() && is_word(kind) && !matches!(self.kind(at + 1), COMMA | RPAREN) => first = Some(at),
                _ => {}
            }
            at = self.mates[at].max(at) + 1;
        }
        None
    }

    /// `MACHINE(int abs(int n))`: what the parentheses at `open` hold may be a
    /// whole declaration.
    fn declares(&mut self, open: usize) {
        if self.kind(open) != LPAREN || self.mates[open] <= open {
            return;
        }
        let (parts, end) = self.parts(open + 1, self.mates[open]);
        let named = parts.last().is_some_and(|part| part.0 == Part::Called && self.holds_parameters(part.1 + 1));
        if parts.len() > 1 && end == self.mates[open] && named {
            self.mark(open, PARAMETERS);
            self.parameters(open);
        }
    }

    /// `int run(void) FAST {`: marks what is before the body at `at`.
    fn define(&mut self, at: usize) {
        let (parts, end) = self.parts(at, self.code.len());
        if self.kind(end) == LBRACE && parts.iter().all(|part| matches!(part.0, Part::Word | Part::Called | Part::Specifier)) {
            for part in parts.iter().filter(|part| part.0 != Part::Specifier) {
                self.mark(part.1, QUALIFIER);
            }
        }
    }

    /// `interface Shape : public Base {`, `STRUCT_STATE {`: a macro stands for
    /// `struct`, so what follows is its body.
    fn aggregate(&mut self, parts: &[Span], end: usize) -> bool {
        let heads = &parts[parts.iter().position(|part| part.0 != Part::Specifier).unwrap_or(0)..];
        let words = heads.iter().filter(|part| part.0 == Part::Word).count();
        let calls = heads.iter().filter(|part| part.0 == Part::Called).count();
        if heads.is_empty() || words + calls < heads.len() || calls > 1 || calls == 1 && heads[0].0 != Part::Called {
            return false;
        }
        let mut open = end;
        if self.kind(end) == COLON && words > 0 {
            while matches!(self.kind(open), COLON | COMMA | IDENT) {
                open += 1;
            }
        }
        if self.kind(open) != LBRACE || self.mates[open] <= open || words == 0 && !self.holds_members(open) {
            return false;
        }
        self.mark(heads[0].1, AGGREGATE);
        self.judged[heads[0].1..open].fill(true);
        self.bodies.push(open);
        true
    }

    /// Marks the macros among the words before `name` that the grammar cannot
    /// tell from the type. It takes some at file scope, unless `strict`.
    fn settle(&mut self, parts: &[Span], name: Option<usize>, strict: bool) {
        let before = &parts[..name.unwrap_or(parts.len())];
        let star = before.iter().position(|part| part.0 == Part::Pointer).unwrap_or(before.len());
        // `char *COUNTED(n) names`
        for part in before[star..].iter().filter(|part| matches!(part.0, Part::Word | Part::Called)) {
            self.mark(part.1, QUALIFIER);
        }
        let head = &before[..star];
        let word = |index: &usize| head[*index].0 == Part::Word;
        let typed = head.iter().position(|part| part.0 == Part::Type).or_else(|| {
            (0..head.len()).rev().filter(word).min_by_key(|&index| self.level(head[index].1))
        });
        let Some(typed) = typed else { return };
        // `vector_t __attribute__((const)) load(int n)`
        for part in head[typed..].iter().filter(|_| head[typed].0 == Part::Word) {
            if matches!(self.kind(part.1), KW_ATTRIBUTE | KW_DECLSPEC) {
                self.mark(part.1, QUALIFIER);
            }
        }
        for index in (0..head.len()).filter(|&index| index != typed && head[index].0 == Part::Called) {
            self.mark(head[index].1, QUALIFIER);
        }
        let others: Vec<usize> = (0..head.len()).filter(word).filter(|&index| index != typed).collect();
        let leading = others.iter().filter(|&&index| index < typed).count();
        let supported = match others.len() {
            _ if strict => others.is_empty(),
            0 | 1 => true,
            2 => leading == 2 && others == [0, 1],
            _ => false,
        };
        if !supported {
            for index in others {
                self.mark(head[index].1, QUALIFIER);
            }
        }
    }

    /// Judges the parameters in the parentheses at `open`.
    fn parameters(&mut self, open: usize) {
        let close = self.mates[open];
        let mut from = open + 1;
        while from < close {
            let mut to = from;
            while to < close && self.kind(to) != COMMA {
                to = self.mates[to].max(to) + 1;
            }
            self.parameter(from, to);
            from = to + 1;
        }
    }

    fn parameter(&mut self, from: usize, to: usize) {
        let (parts, end) = self.parts(from, to);
        let references = parts.iter().map(|part| part.1).filter(|&at| self.kind(at) == AMP);
        self.annotations.extend(references.collect::<Vec<_>>());
        if let ([(Part::Called, start, _)], true) = (&parts[..], end == to) {
            // `run(CHECKED(int *, n), int m)`
            return self.mark(*start, TYPE_MACRO);
        }
        if parts.len() < 2 || !matches!(self.kind(end), COMMA | RPAREN | LBRACKET) {
            return;
        }
        let words: Vec<usize> = (0..parts.len()).filter(|&index| parts[index].0 == Part::Word).collect();
        // The name comes after the type, the pointers and what qualifies them.
        let fixed = parts.iter().rposition(|part| match part.0 {
            Part::Pointer | Part::Type => true,
            Part::Specifier => !matches!(self.kind(part.1), KW_ATTRIBUTE | KW_DECLSPEC),
            _ => false,
        });
        let typed = parts.iter().any(|part| part.0 == Part::Type);
        let pointed = parts.iter().any(|part| part.0 == Part::Pointer);
        let after = match fixed {
            Some(fixed) if typed || pointed || words.first().is_some_and(|&first| first < fixed) => fixed,
            _ => words.first().copied().unwrap_or(0),
        };
        // `int run(int)`
        let function = parts.iter().rposition(|part| part.0 == Part::Called && self.holds_parameters(part.1 + 1)).filter(|&index| index > after);
        if let Some(index) = function {
            self.settle(&parts, function, true);
            return self.parameters(parts[index].1 + 1);
        }
        let names = words.iter().copied().filter(|&index| index > after);
        // `void *key __stored_key`: the plainest spelling is the name.
        let plain = |level: u8| names.clone().rfind(|&index| self.level(parts[index].1) <= level);
        let name = plain(0).or_else(|| plain(1)).or_else(|| names.clone().next_back());
        // One macro before a type is `inside`'s to judge.
        if self.before(from, 1) != EOF && parts[0].0 == Part::Word && Some(0) != name && self.annotates(from + 1, Area::File) {
            let rest = &parts[1..];
            let plain = rest.iter().filter(|part| matches!(part.0, Part::Word | Part::Called)).count();
            // `make(OUT node_t **first)`: the macro is a part of the parameter.
            let directed = parts[1].0 == Part::Word && pointed && name.is_some();
            if !directed && (typed || name.is_some()) && plain <= usize::from(!typed) + usize::from(name.is_some()) {
                return;
            }
        }
        self.settle(&parts, name, true);
    }

    /// Judges the words after a pointer in parentheses, and a macro before one:
    /// `int (*NONNULL run)(void)`, `void (CALL run)(void)`.
    fn pointed(&mut self, at: usize, area: Area) {
        let (parts, end) = self.parts(at + 1, self.mates[at]);
        let declares = matches!(area, Area::File | Area::Members) && self.kind(self.mates[at] + 1) == LPAREN;
        if declares {
            self.parameters(self.mates[at] + 1);
        }
        // `(*mask & bit)`
        let operates = !declares && parts.iter().skip_while(|part| part.0 == Part::Pointer).any(|part| part.0 == Part::Pointer);
        match parts[..] {
            _ if operates => {}
            [(Part::Pointer, ..), .., (last, start, _)] if end == self.mates[at] || self.kind(end) == LBRACKET => {
                if last == Part::Called && declares && !self.holds_parameters(start + 1) {
                    self.mark(start, NAMING);
                }
                for part in &parts[..parts.len() - 1] {
                    if matches!(part.0, Part::Word | Part::Called) {
                        self.mark(part.1, QUALIFIER);
                    }
                }
            }
            [(Part::Word, start, _), (Part::Word, ..)] if declares && end == self.mates[at] && self.kind(end + 2) != RPAREN => {
                self.mark(start, QUALIFIER);
            }
            _ => {}
        }
    }

    /// `} ALIGNED(8);`: what stands between a body and the end of the item.
    fn trailing(&mut self, at: usize) {
        let (parts, end) = self.parts(at, self.code.len());
        if !matches!(self.kind(end), SEMI | COMMA | ASSIGN | LBRACKET) {
            return;
        }
        let name = parts.iter().position(|part| part.0 == Part::Word && (self.level(part.1) == 0 || parts.len() == 1));
        for part in &parts[..name.unwrap_or(parts.len())] {
            if matches!(part.0, Part::Word | Part::Called) {
                self.mark(part.1, QUALIFIER);
            }
        }
    }

    pub fn run(&mut self) {
        // The brackets around the token, each with what it holds.
        let mut open: Vec<(usize, Area)> = Vec::new();
        // What comes after a macro that is a statement.
        let mut closed = 0;
        // What comes after a body.
        let mut bodied = usize::MAX;
        // An initializer is being read at file scope.
        let mut assigned = false;
        for at in 0..self.code.len() {
            if self.before(at, 1) == STR && self.before(at, 2) == KW_EXTERN {
                self.marks.push((at, LINKED));
            }
            let area = open.last().map_or(Area::File, |bracket| bracket.1);
            let bracket = open.last().map_or(EOF, |bracket| self.kind(bracket.0));
            let kind = self.kind(at);
            let items = matches!(area, Area::File | Area::Members) && !matches!(bracket, LPAREN | LBRACKET);
            if items && !self.judged[at] && (is_word(kind) || matches!(kind, KW_ATTRIBUTE | KW_EXTENSION)) && (self.begins(at) || closed == at) {
                match bodied == at {
                    true => self.trailing(at),
                    false => self.declaration(at, area == Area::Members),
                }
            }
            match kind {
                // `[range(0, 9)] int size`: an attribute of an interface file.
                LBRACKET if area != Area::Values && self.mates[at] > at && self.leads(at, bracket) => {
                    self.annotations.extend(at..=self.mates[at]);
                    self.judged[at..=self.mates[at]].fill(true);
                    closed = self.mates[at] + 1;
                    open.push((at, area));
                }
                LPAREN if self.mates[at] > at => {
                    if matches!(self.kind(at + 1), STAR | CARET | IDENT) {
                        self.pointed(at, area);
                    }
                    if bracket == LPAREN && self.is_prototype_argument(at, area) {
                        self.mark(at, PARAMETERS);
                        self.parameters(at);
                    }
                    open.push((at, area));
                }
                LBRACKET if self.mates[at] > at => open.push((at, area)),
                LBRACE if self.mates[at] > at => {
                    let block = self.is_block_argument(at);
                    if block {
                        self.mark(at, BLOCK);
                    }
                    open.push((at, if block { Area::Block } else { self.area(at, area) }));
                }
                RPAREN | RBRACKET | RBRACE if self.mates[at] < at => {
                    if kind == RBRACE && matches!(area, Area::Members | Area::Values) {
                        bodied = at + 1;
                    }
                    while open.pop().is_some_and(|bracket| bracket.0 > self.mates[at]) {}
                }
                // `return __extension__ (vec){ 0 };`
                KW_EXTENSION if self.kind(at + 1) == LPAREN || !self.begins(at) && !matches!(area, Area::File | Area::Members) => self.annotations.push(at),
                ASSIGN if area == Area::File => assigned = true,
                SEMI => assigned = false,
                IDENT if self.judged[at] => {
                    if self.marks.iter().rev().take(32).any(|mark| *mark == (at, STATEMENT_MACRO)) {
                        closed = self.past(at);
                    }
                }
                // `struct EXPORTED node {`
                IDENT if matches!(self.before(at, 1), KW_STRUCT | KW_UNION) && self.kind(at + 1) == IDENT && self.kind(at + 2) == LBRACE => {
                    self.annotations.push(at);
                }
                IDENT if bracket == LPAREN && self.is_selector(at) => self.mark(at, SELECTOR),
                IDENT if area == Area::Values && self.kind(at.wrapping_sub(1)) == IDENT && matches!(self.before(at, 2), COMMA | LBRACE) => {
                    // `RED DEPRECATED("use BLUE") = 1`
                    if bracket == LBRACE && matches!(self.kind(self.past(at)), ASSIGN | COMMA | RBRACE) {
                        self.mark(at, QUALIFIER);
                    }
                }
                IDENT if matches!(bracket, LPAREN | LBRACKET) => self.inside(at, bracket, area, assigned),
                IDENT if area == Area::Members && kind == IDENT && self.kind(at + 1) == COLON && self.begins(at) && self.opens_line(at + 2) => {
                    self.mark(at, LABEL);
                }
                IDENT => {
                    let begins = closed == at || self.begins(at);
                    if begins && self.is_statement(at, area) {
                        self.mark(at, STATEMENT_MACRO);
                        closed = self.past(at);
                        if area == Area::File {
                            self.declares(at + 1);
                        }
                    } else if area != Area::Values {
                        self.outside(at, area, begins);
                    }
                }
                kind if bracket == LPAREN && self.is_operator_argument(at, kind) => self.mark(at, OPERATOR_ARG),
                _ => {}
            }
        }
        self.marks.sort_by_key(|mark| mark.0);
        self.annotations.sort_unstable();
        self.annotations.dedup();
    }

    /// Whether the bracket at `at` opens an item or a parameter.
    fn leads(&self, at: usize, around: Kind) -> bool {
        let mut next = self.mates[at] + 1;
        // `[case(1)] [string] text_t name;`
        while self.kind(next) == LBRACKET && self.mates[next] > next {
            next = self.mates[next] + 1;
        }
        let declares = |kind: Kind| kind == IDENT || is_type_word(kind) || is_specifier(kind);
        let c23 = self.kind(at + 1) == LBRACKET && self.mates[at + 1] + 1 == self.mates[at] && self.kind(at + 2) == IDENT;
        (matches!(self.kind(at + 1), IDENT | KW_CASE | KW_DEFAULT) || c23)
            && declares(self.kind(next))
            && match self.before(at, 1) {
                KW_TYPEDEF => true,
                STR if self.before(at, 2) == KW_EXTERN => true,
                LPAREN | COMMA => around == LPAREN,
                EOF | SEMI | LBRACE | RBRACE | RBRACKET => around != LPAREN,
                _ => false,
            }
    }

    /// `REDIRECT(open, (const char *path, int flags), open64)`
    fn is_prototype_argument(&self, at: usize, area: Area) -> bool {
        let argues = matches!(self.before(at, 1), LPAREN | COMMA) && matches!(self.kind(self.mates[at] + 1), COMMA | RPAREN);
        if !argues || matches!(self.before(at, 2), KW_ATTRIBUTE | KW_DECLSPEC) {
            return false;
        }
        if matches!(area, Area::File | Area::Members) && self.kind(at + 1) != RPAREN && self.holds_parameters(at) {
            return true;
        }
        (at + 1..self.mates[at]).any(|at| self.kind(at) == COMMA || self.kind(at) == IDENT && self.kind(at + 1) == RPAREN)
            && {
                let first = self.kind(at + 1);
                is_type_word(first) || is_specifier(first) || first == IDENT && matches!(self.kind(at + 2), IDENT)
            }
    }

    /// `NAME(Queue.init(label:target:))`: the name of a function elsewhere.
    fn is_selector(&self, at: usize) -> bool {
        let mut end = at;
        while self.kind(end) == IDENT && self.kind(end + 1) == COLON {
            end += 2;
        }
        end > at && self.kind(end) == RPAREN && self.before(at, 1) == LPAREN && self.before(at, 2) == IDENT
    }

    /// `ON_EACH(cpu, { start(cpu); })`: an argument may be a block.
    fn is_block_argument(&self, at: usize) -> bool {
        let argues = match self.before(at, 1) {
            LPAREN => self.before(at, 2) == IDENT,
            COMMA => true,
            _ => false,
        };
        argues && matches!(self.kind(self.mates[at] + 1), COMMA | RPAREN) && matches!(self.before(self.mates[at], 1), SEMI | RBRACE) && {
            let mut inner = at + 1;
            while inner < self.mates[at] && self.kind(inner) != SEMI && !is_control(self.kind(inner)) {
                inner = self.mates[inner].max(inner) + 1;
            }
            inner < self.mates[at]
        }
    }

    /// What the brace at `at` holds, inside `around`.
    fn area(&self, at: usize, around: Area) -> Area {
        if self.bodies.contains(&at) {
            return Area::Members;
        }
        // `struct PACKED node {`, `enum __attribute__((packed)) color {`. But
        // `struct node make(int id) {` is a function.
        let mut head = at;
        let called = self.before(at, 1) == RPAREN && self.before(self.mates[at - 1], 1) == IDENT;
        // `struct TAG(node) {`
        if called {
            match self.before(self.mates[at - 1], 2) {
                KW_STRUCT | KW_UNION => return Area::Members,
                KW_ENUM => return Area::Values,
                _ => {}
            }
        }
        for _ in 0..if called { 0 } else { 5 } {
            match self.before(head, 1) {
                KW_STRUCT | KW_UNION => return Area::Members,
                KW_ENUM => return Area::Values,
                IDENT | KW_ATTRIBUTE | KW_DECLSPEC | COLON => head -= 1,
                RPAREN if self.mates[head - 1] < head - 1 => head = self.mates[head - 1],
                _ => break,
            }
        }
        match self.before(at, 1) {
            STR => around,
            ASSIGN | COMMA | LPAREN | RBRACKET => Area::Values,
            // `(point){ 1, 2 }` is a value, `if (x) {` and `f(x) {` are not.
            RPAREN if around != Area::Values => match self.before(self.mates[at - 1], 1) {
                IDENT | RPAREN | KW_IF | KW_WHILE | KW_FOR | KW_SWITCH | KW_ATTRIBUTE | KW_DECLSPEC => Area::Block,
                _ => Area::Values,
            },
            _ if around == Area::Values => Area::Values,
            _ => Area::Block,
        }
    }

    /// Whether a statement, a member or an item may begin at `at`.
    fn begins(&self, at: usize) -> bool {
        match self.before(at, 1) {
            EOF | SEMI | LBRACE | RBRACE | COLON | KW_ELSE | KW_DO => true,
            // `extern "C++" int run(void);`
            STR => self.before(at, 2) == KW_EXTERN,
            RPAREN => matches!(self.before(self.mates[at - 1], 1), KW_IF | KW_FOR | KW_WHILE | KW_SWITCH),
            _ => false,
        }
    }

    /// Whether the macro at `at` is a whole statement that has no `;`.
    fn is_statement(&self, at: usize, area: Area) -> bool {
        let next = self.past(at);
        let (called, kind) = (next > at + 1, self.kind(next));
        let new_line = self.opens_line(next);
        match area {
            Area::Block => match kind {
                RBRACE => true,
                IDENT => {
                    let after = self.kind(next + 1);
                    let declares = matches!(after, SEMI | ASSIGN | COMMA | LBRACKET);
                    let acts = matches!(after, ARROW | DOT | INCREMENT | DECREMENT | PLUS_EQ | MINUS_EQ | PIPE_EQ | AMP_EQ);
                    acts || if called { new_line || !declares } else { new_line && !declares }
                }
                kind if is_control(kind) => true,
                kind => is_word(kind) && (called || new_line),
            },
            Area::Members => called && (matches!(kind, RBRACE | SEMI) || is_word(kind) && new_line),
            Area::File if called => kind == IDENT && !new_line && matches!(self.kind(next + 1), IDENT | STAR),
            // Alone between directives, or the last word of the file.
            Area::File => {
                self.opens_line(at)
                    && match self.code.get(next) {
                        None => true,
                        Some(token) => token.after_directive && !(token.kind == IDENT && self.kind(next + 1) == LPAREN),
                    }
            }
            Area::Values => false,
        }
    }

    /// Marks the word at `at`, which is in no parentheses.
    fn outside(&mut self, at: usize, area: Area, begins: bool) {
        let next = self.past(at);
        let kind = self.kind(next);
        if next == at + 1 {
            // `node *CALL make(void)`, `static FAST node_t CALL make(void)`: how
            // a function is called.
            let declares = match self.before(at, 1) {
                STAR if area == Area::Members => self.holds_parameters(next + 1),
                STAR => area != Area::Block,
                IDENT => {
                    let words = (1..5).take_while(|&back| self.before(at, back) == IDENT).count();
                    area == Area::File && (words == 3 || words == 2 && is_specifier(self.before(at, 3)))
                }
                _ => false,
            };
            // `state_t state UNUSED = STOP;`, `char names[2] UNUSED = "a";`
            let trails = kind == ASSIGN
                && match self.before(at, 1) {
                    IDENT => match self.before(at, 2) {
                        KW_STRUCT | KW_UNION | KW_ENUM => false,
                        // `LOCAL state_t state = STOP;` has as many words.
                        IDENT => self.level(at) == 2,
                        kind => kind == STAR || is_type_word(kind),
                    },
                    last => last == RBRACKET,
                };
            // `ATOMIC int paused;`
            let leads = (begins || area == Area::Block && is_specifier(self.before(at, 1))) && area != Area::File && !self.opens_line(next) && (is_type_word(kind) || is_specifier(kind));
            // `vector bool int mask = compare(a, b);`
            if begins && area == Area::Block && kind == IDENT && is_type_word(self.kind(next + 1)) && !self.opens_line(next) {
                self.annotations.extend([at, next]);
                return;
            }
            if trails || leads || declares && kind == IDENT && self.kind(next + 1) == LPAREN {
                self.annotations.push(at);
            }
            return;
        }
        let specified = is_specifier(self.before(at, 1));
        if !begins && !specified {
            return;
        }
        let name = self.past_pointers(next);
        // `T(node) *(*make)(void);`
        let pointer = kind == STAR && self.kind(name) == LPAREN && area != Area::Block;
        if self.kind(name) != IDENT && !pointer {
            return;
        }
        let after = self.kind(name + 1);
        let typed = match area {
            _ if specified => true,
            Area::Block if kind == IDENT => matches!(after, SEMI | ASSIGN | COMMA | LBRACKET),
            Area::Block => after == ASSIGN,
            Area::File if kind == IDENT => !self.opens_line(next) || self.is_prototype(name),
            _ => true,
        };
        if typed {
            self.mark(at, TYPE_MACRO);
        }
    }

    /// Whether `name(…);` at `at` has parameters, as `find(const map_t map)`.
    fn is_prototype(&self, at: usize) -> bool {
        let end = self.past(at);
        self.kind(end) == SEMI
            && (at + 2..end).any(|at| match self.kind(at) {
                IDENT => self.kind(at + 1) == IDENT || self.kind(at + 1) == STAR && matches!(self.kind(self.past_pointers(at + 1)), IDENT | COMMA | RPAREN),
                kind => is_type_word(kind) || is_specifier(kind),
            })
    }

    /// Marks the word at `at`, which is in parentheses or brackets.
    fn inside(&mut self, at: usize, bracket: Kind, area: Area, assigned: bool) {
        let next = self.past(at);
        let kind = self.kind(next);
        let first = matches!(self.before(at, 1), LPAREN | COMMA);
        if bracket == LBRACKET {
            // `int state[AT_LEAST 8]`.
            if self.before(at, 1) == LBRACKET && kind == NUMBER {
                self.annotations.push(at);
            }
            return;
        }
        let name = self.past_pointers(next);
        let ends = matches!(self.kind(name), COMMA | RPAREN);
        let pointed = (next..name).any(|at| self.kind(at) == STAR);
        if next > at + 1 {
            // `FIELDS(field(int, a) field(int, b))`: calls in a row name nothing.
            let calls = kind == IDENT && self.kind(name + 1) == LPAREN;
            let parameter = first && !assigned && !calls && matches!(area, Area::File | Area::Members);
            let typed = if is_specifier(self.before(at, 1)) || parameter {
                self.kind(name) == IDENT || pointed && ends
            } else {
                first && pointed && ends
            };
            if typed {
                self.mark(at, TYPE_MACRO);
            }
        } else if first && pointed && ends && !self.is_cast(at, name) {
            self.mark(at, TYPE_ARGUMENT);
        } else if self.is_vector_cast(at) {
            // `(vector bool char)value`
            self.annotations.push(at);
        } else if first && self.annotates(next, area) {
            self.annotations.push(at);
        }
    }

    /// Whether `at` is a bare operator token passed as a macro argument, as
    /// `BITOP(byteset, *c, |=)`, `BITOP(byteset, *c, &)`, or `APPLY(a, >>)`.
    fn is_operator_argument(&self, at: usize, kind: Kind) -> bool {
        if !matches!(self.before(at, 1), LPAREN | COMMA) {
            return false;
        }
        if kind == STAR && self.before(at, 1) == COMMA && self.before(at, 2) == NUMBER && self.before(at, 3) == IDENT {
            // `__builtin_available(macOS 10.9, iOS 7, *)`: `*` belongs to `platform_version`.
            return false;
        }
        if kind == STAR && self.before(at, 1) == LPAREN && self.kind(at + 1) == RPAREN
            && matches!(self.kind(at + 2), LPAREN | LBRACKET)
        {
            // `void (*)(void)` / `int (*)[N]`: abstract pointer declarator, not a macro operator argument.
            return false;
        }
        let end = if kind == GT_JOINED && matches!(self.kind(at + 1), GT | GE) {
            at + 2
        } else if matches!(
            kind,
            PLUS | MINUS | STAR | SLASH | PERCENT | AMP | PIPE | CARET | SHL
                | ASSIGN | PLUS_EQ | MINUS_EQ | STAR_EQ | SLASH_EQ | PERCENT_EQ
                | AMP_EQ | PIPE_EQ | CARET_EQ | SHL_EQ
                | EQ | NE | LT | LE | GT | GE | ANDAND | OROR | BANG | TILDE
                | INCREMENT | DECREMENT
        ) {
            at + 1
        } else {
            return false;
        };
        matches!(self.kind(end), COMMA | RPAREN)
    }

    /// Whether `at` is one of two names before a type that fills parentheses.
    fn is_vector_cast(&self, at: usize) -> bool {
        let first = if self.before(at, 1) == IDENT { at - 1 } else { at };
        let mut end = first + 2;
        while is_type_word(self.kind(end)) || self.kind(end) == STAR {
            end += 1;
        }
        self.before(first, 1) == LPAREN && self.kind(first + 1) == IDENT && is_type_word(self.kind(first + 2)) && self.kind(end) == RPAREN
    }

    /// Whether `(` at the left of `at` and `)` at `end` hold only a type.
    fn is_cast(&self, at: usize, end: usize) -> bool {
        self.before(at, 1) == LPAREN && self.kind(end) == RPAREN && self.before(at, 2) != IDENT
    }

    /// Whether what is at `next` is complete, so the word before it annotates.
    fn annotates(&self, next: usize, area: Area) -> bool {
        match self.kind(next) {
            KW_CONST | KW_VOLATILE => {
                let typed = (next + 1..).find(|&at| !is_specifier(self.kind(at))).unwrap_or(next);
                match self.kind(typed) {
                    IDENT => matches!(self.kind(typed + 1), IDENT | STAR),
                    kind => is_type_word(kind),
                }
            }
            IDENT if self.kind(next + 1) == STAR => true,
            // `f(AS_TEXT name(node))`; in a header `T name(int)` is a parameter.
            IDENT if self.kind(next + 1) == LPAREN => {
                area == Area::Block && matches!(self.kind(self.past(next)), COMMA | RPAREN)
            }
            kind => is_type_word(kind),
        }
    }
}
