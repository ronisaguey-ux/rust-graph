//! The tokens of a C++ file with their brackets paired, `<` and `>` included.
//!
//! `a < b` compares and `a<b>` names a type. The words decide which: what is
//! before the `<`, whether a `>` closes it before the statement ends, and
//! whether what is after that `>` can follow a name. Only a table of types could
//! do better, and a file does not hold all of its types.

use super::cpp::*;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, EOF, WHITESPACE};

/// How many tokens a `<` may be from its `>`.
const REACH: usize = 4096;

/// A token that is neither blank nor a comment nor a directive.
#[derive(Clone, Copy)]
pub(super) struct Code {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
}

pub(super) struct Brackets<'a> {
    pub src: &'a [u8],
    pub code: Vec<Code>,
    /// The bracket that belongs to each bracket; any other token has itself.
    pub mates: Vec<usize>,
    /// Blanks, comments and directives.
    pub gaps: Vec<Code>,
}

/// An `#if` whose `#endif` has not been read.
struct Branch {
    /// How many tokens were read before it.
    start: usize,
    /// The branch that is read now gives another ending to the same statement.
    skips: bool,
}

/// Follows a directive. The branches of an `#if` are read one after the other
/// if each holds whole statements. If they are pieces of one statement, such as
/// two headers of the same function, only the first is read. A branch that
/// takes a function away (`= delete;`) gives way to the one that defines it.
fn branch(
    src: &[u8],
    directive: &[u8],
    code: &mut Vec<Code>,
    gaps: &mut Vec<Code>,
    branches: &mut Vec<Branch>,
    skip_depth: &mut u32,
) {
    let word = directive[1..].trim_ascii_start();
    if word.starts_with(b"if") {
        branches.push(Branch { start: code.len(), skips: false });
    } else if word.starts_with(b"endif") {
        if let Some(popped) = branches.pop() {
            if popped.skips {
                *skip_depth -= 1;
            }
        }
    } else if word.starts_with(b"el") {
        if let Some(branch) = branches.last_mut() {
            let start = branch.start.min(code.len());
            if matches!(code[start..], [Code { kind: ASSIGN, .. }, Code { kind: KW_DELETE, .. }, Code { kind: SEMI, .. }]) {
                gaps.extend(code.drain(start..).map(|token| Code { kind: COMMENT, ..token }));
                gaps.sort_by_key(|gap| gap.start);
            }
            let (before, first) = code.split_at(start);
            let whole = |tokens: &[Code]| {
                tokens.last().is_none_or(|token| matches!(token.kind, SEMI | LBRACE | RBRACE | COMMA | COLON))
            };
            let count = |kind: Kind| first.iter().filter(|token| token.kind == kind).count();
            let balanced = count(LBRACE) == count(RBRACE) && count(LPAREN) == count(RPAREN);
            let before = whole(before) || is_macro_line(src, before, false);
            let first_whole = whole(first) || is_macro_line(src, first, true);
            let should_skip = !first.is_empty() && !(before && first_whole && balanced);
            if should_skip && !branch.skips {
                branch.skips = true;
                *skip_depth += 1;
            }
        }
    }
}

/// `BEGIN_NAMESPACE` or `DECLARE(node, 1)` on a line of its own, which are
/// whole without a `;`.
fn is_macro_line(src: &[u8], tokens: &[Code], called: bool) -> bool {
    let mut at = tokens.len();
    if tokens.last().is_some_and(|token| token.kind == RPAREN) {
        let mut depth = 0;
        while at > 0 {
            at -= 1;
            match tokens[at].kind {
                RPAREN => depth += 1,
                LPAREN => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                break;
            }
        }
    } else if called {
        return false;
    }
    let Some(name) = at.checked_sub(1).map(|name| tokens[name]) else { return false };
    let opens = at < 2 || src[tokens[at - 2].end..name.start].contains(&b'\n');
    let word = &src[name.start..name.end];
    name.kind == IDENT && opens && word.len() > 2 && !word.iter().any(u8::is_ascii_lowercase)
}

impl<'a> Brackets<'a> {
    pub fn new(src: &'a [u8]) -> Self {
        let (mut code, mut gaps, mut cursor) = (
            Vec::with_capacity(src.len() / 5),
            Vec::with_capacity(src.len() / 6),
            Cursor::new(src),
        );
        let mut branches = Vec::new();
        let mut skip_depth = 0u32;
        while !cursor.at_end() {
            let start = cursor.pos();
            let kind = spell(&mut cursor);
            let token = Code { kind, start, end: cursor.pos() };
            if kind == DIRECTIVE {
                branch(src, &src[start..token.end], &mut code, &mut gaps, &mut branches, &mut skip_depth);
            }
            match kind {
                WHITESPACE | COMMENT | DIRECTIVE => gaps.push(token),
                _ if skip_depth > 0 => gaps.push(Code { kind: COMMENT, ..token }),
                _ => code.push(token),
            }
        }
        let mates = (0..code.len()).collect();
        let mut brackets = Brackets { src, code, mates, gaps };
        let around = brackets.pair();
        for index in (0..brackets.code.len()).rev() {
            let close = brackets.mate(index);
            if brackets.kind(index) == LBRACKET && brackets.kind(index + 1) == LBRACKET && brackets.mate(index + 1) + 1 == close {
                (brackets.code[index].kind, brackets.code[close].kind) = (ATTRIBUTE_OPEN, ATTRIBUTE_END);
            }
            if brackets.kind(index) == LT {
                if let Some(close) = brackets.angle(index, &around) {
                    brackets.join(index, close);
                    (brackets.code[index].kind, brackets.code[close].kind) = (ANGLE, ANGLE_END);
                }
            }
        }
        brackets
    }

    pub fn kind(&self, index: usize) -> Kind {
        self.code.get(index).map_or(EOF, |token| token.kind)
    }

    /// The kind before `index`.
    pub fn before(&self, index: usize) -> Kind {
        index.checked_sub(1).map_or(EOF, |index| self.kind(index))
    }

    pub fn text(&self, index: usize) -> &'a [u8] {
        self.code.get(index).map_or(b"", |token| &self.src[token.start..token.end])
    }

    /// The index after the bracket at `index`, or after the token there.
    pub fn past(&self, index: usize) -> usize {
        self.mates.get(index).map_or(index, |&mate| mate.max(index)) + 1
    }

    /// Whether a bracket opens at `index` and closes.
    pub fn opens(&self, index: usize) -> bool {
        self.mates.get(index).is_some_and(|&mate| mate > index)
    }

    /// The bracket that closes the one at `index`.
    pub fn mate(&self, index: usize) -> usize {
        self.mates.get(index).copied().unwrap_or(index)
    }

    fn join(&mut self, open: usize, close: usize) {
        (self.mates[open], self.mates[close]) = (close, open);
    }

    /// Pairs `(`, `[` and `{`, and tells which bracket is around each token. A
    /// `}` also ends what is still open inside its block; a `)` never ends a block.
    fn pair(&mut self) -> Vec<Kind> {
        let (mut open, mut around) = (Vec::<usize>::new(), Vec::with_capacity(self.code.len()));
        for index in 0..self.code.len() {
            around.push(open.last().map_or(EOF, |&at| self.kind(at)));
            let opener = match self.kind(index) {
                LPAREN | LBRACKET | LBRACE => {
                    open.push(index);
                    continue;
                }
                RPAREN => LPAREN,
                RBRACKET => LBRACKET,
                RBRACE => LBRACE,
                _ => continue,
            };
            let reach = open.iter().rposition(|&at| self.kind(at) == opener || (self.kind(at) == LBRACE && opener != LBRACE));
            if let Some(at) = reach.filter(|&at| self.kind(open[at]) == opener) {
                self.join(open[at], index);
                open.truncate(at);
            }
        }
        around
    }

    /// The `>` that closes the `<` at `open`, if it opens template arguments.
    /// Every later `<` has been judged.
    fn angle(&self, open: usize, around: &[Kind]) -> Option<usize> {
        let before = self.before(open);
        // `value.template operator()<T>()`
        let called = before == RPAREN && open >= 3 && self.kind(open - 2) == LPAREN && self.kind(open - 3) == KW_OPERATOR;
        let named = before == IDENT || called && matches!(self.before(open - 3), KW_TEMPLATE | DOT | ARROW);
        if !named && !matches!(before, KW_TEMPLATE | KW_STATIC_CAST | KW_DYNAMIC_CAST | KW_REINTERPRET_CAST | KW_CONST_CAST | RBRACKET) {
            return None;
        }
        // `a < b && c > d` compares twice, unless it stands where a type does.
        let (mut index, mut compares) = (open + 1, false);
        let close = loop {
            match self.kind(index) {
                GT | GT_JOINED => break index,
                LPAREN | LBRACKET | LBRACE if !self.opens(index) => return None,
                RPAREN | RBRACKET | RBRACE | SEMI | EOF | KW_RETURN | KW_IF | KW_ELSE | INCREMENT | DECREMENT => return None,
                ASSIGN if before != KW_TEMPLATE && before != RBRACKET => return None,
                OROR | QUESTION | DOT | ARROW => compares = true,
                ANDAND if !matches!(self.kind(index + 1), GT | GT_JOINED | COMMA | ELLIPSIS) => compares = true,
                _ => {}
            }
            index = self.past(index);
            if index - open > REACH {
                return None;
            }
        };
        let after = self.kind(close + 1);
        if before == RBRACKET {
            return (after == LPAREN || after == LBRACE).then_some(close);
        }
        if !named {
            return Some(close);
        }
        let value = matches!(after, NUMBER | STR | CHAR_LITERAL | KW_TRUE | KW_FALSE | KW_NULLPTR | KW_THIS | KW_SIZEOF | BANG | MINUS);
        if value || (compares && matches!(after, IDENT | LPAREN) && !self.stands_as_type(open, around)) {
            return None;
        }
        Some(close)
    }

    /// Whether the name before `open` begins what a type may begin.
    fn stands_as_type(&self, open: usize, around: &[Kind]) -> bool {
        let mut start = open - 1;
        while start >= 2 && self.kind(start - 1) == SCOPE && self.kind(start - 2) == IDENT {
            start -= 2;
        }
        matches!(around[open], EOF | LBRACE)
            && matches!(
                self.before(start),
                EOF | SEMI | LBRACE | RBRACE | GT | GT_JOINED | COLON | KW_TYPENAME | KW_CONST | KW_STATIC | KW_INLINE | KW_CONSTEXPR
                    | KW_VIRTUAL | KW_FRIEND | KW_EXTERN | KW_EXPLICIT | IDENT
            )
    }
}
