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
    /// It has no small letter, as most macros.
    pub shouts: bool,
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
}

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
        Shaper { code, mates, marks: Vec::new(), annotations: Vec::new() }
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

    pub fn run(&mut self) {
        // The brackets around the token, each with what it holds.
        let mut open: Vec<(usize, Area)> = Vec::new();
        // The last token of a macro that is a statement.
        let mut closed = usize::MAX;
        // An initializer is being read at file scope.
        let mut assigned = false;
        for at in 0..self.code.len() {
            let area = open.last().map_or(Area::File, |bracket| bracket.1);
            let bracket = open.last().map_or(EOF, |bracket| self.kind(bracket.0));
            match self.kind(at) {
                LPAREN | LBRACKET if self.mates[at] > at => open.push((at, area)),
                LBRACE if self.mates[at] > at => open.push((at, self.area(at, area))),
                RPAREN | RBRACKET | RBRACE if self.mates[at] < at => {
                    while open.pop().is_some_and(|bracket| bracket.0 > self.mates[at]) {}
                }
                ASSIGN if area == Area::File => assigned = true,
                SEMI => assigned = false,
                IDENT if matches!(bracket, LPAREN | LBRACKET) => self.inside(at, bracket, area, assigned),
                IDENT => {
                    let begins = closed == at.wrapping_sub(1) || self.begins(at);
                    if begins && self.is_statement(at, area) {
                        self.marks.push((at, STATEMENT_MACRO));
                        closed = self.past(at) - 1;
                    } else if area != Area::Values {
                        self.outside(at, area, begins);
                    }
                }
                _ => {}
            }
        }
    }

    /// What the brace at `at` holds, inside `around`.
    fn area(&self, at: usize, around: Area) -> Area {
        // `struct PACKED node {`, `enum __attribute__((packed)) color {`.
        let mut head = at;
        for _ in 0..5 {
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
                        IDENT => self.code[at].shouts,
                        kind => kind == STAR || is_type_word(kind),
                    },
                    last => last == RBRACKET,
                };
            // `ATOMIC int paused;`
            let leads = begins && area != Area::File && !self.opens_line(next) && (is_type_word(kind) || is_specifier(kind));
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
            self.marks.push((at, TYPE_MACRO));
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
            let parameter = first && !assigned && matches!(area, Area::File | Area::Members);
            let typed = if is_specifier(self.before(at, 1)) || parameter {
                self.kind(name) == IDENT || pointed && ends
            } else {
                first && pointed && ends
            };
            if typed {
                self.marks.push((at, TYPE_MACRO));
            }
        } else if first && pointed && ends && !self.is_cast(at, name) {
            self.marks.push((at, TYPE_ARGUMENT));
        } else if first && self.annotates(next, area) {
            self.annotations.push(at);
        }
    }

    /// Whether `(` at the left of `at` and `)` at `end` hold only a type.
    fn is_cast(&self, at: usize, end: usize) -> bool {
        self.before(at, 1) == LPAREN && self.kind(end) == RPAREN && self.before(at, 2) != IDENT
    }

    /// Whether what is at `next` is complete, so the word before it annotates.
    fn annotates(&self, next: usize, area: Area) -> bool {
        match self.kind(next) {
            KW_CONST | KW_VOLATILE => match self.kind(next + 1) {
                IDENT => matches!(self.kind(next + 2), IDENT | STAR),
                kind => is_type_word(kind),
            },
            IDENT if self.kind(next + 1) == STAR => true,
            // `f(AS_TEXT name(node))`; in a header `T name(int)` is a parameter.
            IDENT if self.kind(next + 1) == LPAREN => {
                area == Area::Block && matches!(self.kind(self.past(next)), COMMA | RPAREN)
            }
            kind => is_type_word(kind),
        }
    }
}
