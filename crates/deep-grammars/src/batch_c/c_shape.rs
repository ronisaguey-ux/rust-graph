//! Decides what the macros of a C file stand for, before the file is parsed.
//!
//! The preprocessor is not run, so a macro is a word like any other, and its
//! first tokens do not tell what it is: `LOCK(x)` may be a statement without
//! its `;`, the type of a declaration or a call. What stands around it does.
//! `shape` pairs the brackets of a file and looks at each word once:
//!
//! - `STATEMENT_MACRO` is put before a macro that is a statement, a member or
//!   an item of its own: `GUARD(x)` with another statement on the next line.
//! - `TYPE_MACRO` is put before a macro that names a type: `T(node) *next;`.
//! - `TYPE_ARGUMENT` is put before an argument that is a type: `f(node *)`.
//! - A word that only annotates its neighbour, `UNUSED` in `UNUSED node *n`,
//!   becomes `ANNOTATION`, which is trivia.

use super::c::*;
use super::c_marks::{Code, Shaper};
use super::feed::Token;
use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, COMMENT, WHITESPACE};

/// An `#if` whose `#endif` has not been read.
struct Branch {
    /// How many tokens were read before it.
    start: usize,
    /// Another branch has been read before the one that is read now.
    follows: bool,
    /// The branch that is read now is another ending of the same statement.
    skips: bool,
    /// `#if 0`: disabled branch, re-enabled at `#else`/`#elif`.
    dead: bool,
}

fn is_if_zero(directive: &[u8]) -> bool {
    let text = directive[1..].trim_ascii();
    let end = text.iter().position(|byte| !byte.is_ascii_alphabetic()).unwrap_or(text.len());
    if &text[..end] != b"if" {
        return false;
    }
    let cond = &text[end..];
    let sl = cond.windows(2).position(|pair| pair == b"//").unwrap_or(cond.len());
    let bl = cond.windows(2).position(|pair| pair == b"/*").unwrap_or(cond.len());
    cond[..sl.min(bl)].trim_ascii() == b"0"
}

/// Follows a directive.
fn direct(directive: &[u8], code: &[Code], branches: &mut Vec<Branch>) {
    let word = directive[1..].trim_ascii_start();
    if word.starts_with(b"if") {
        let dead = is_if_zero(directive);
        branches.push(Branch { start: code.len(), follows: false, skips: dead, dead });
    } else if word.starts_with(b"endif") {
        branches.pop();
    } else if let (true, Some(branch)) = (word.starts_with(b"el"), branches.last_mut()) {
        if branch.dead {
            branch.dead = false;
            branch.skips = false;
            branch.follows = false;
            branch.start = code.len();
        } else {
            let read = &code[branch.start.min(code.len())..];
            let count = |kind: Kind| read.iter().filter(|token| token.kind == kind).count();
            branch.follows = !read.is_empty();
            branch.skips |= count(LPAREN) != count(RPAREN);
        }
    }
}

/// Whether a value that ends in `last` is followed by another one, which is
/// what two branches of an `#if` look like when each is half of an expression.
fn repeats(last: Kind, next: Kind) -> bool {
    matches!(last, IDENT | NUMBER | STR | CHAR_LITERAL | RPAREN | RBRACKET) && matches!(next, NUMBER | BANG | TILDE | CHAR_LITERAL)
}

/// How much a word looks like a macro: 2 when it has no small letter, 1 when it
/// starts as a reserved word does. `virtual` is never the name of a type.
fn level(kind: Kind, text: &[u8]) -> u8 {
    match text {
        _ if kind != IDENT => 0,
        b"virtual" => 3,
        _ if !text.iter().any(u8::is_ascii_lowercase) => 2,
        _ => u8::from(text.starts_with(b"__")),
    }
}

pub(super) fn shape(src: &[u8]) -> Vec<Token> {
    let (mut tokens, mut code) = (Vec::new(), Vec::<Code>::new());
    let mut branches = Vec::new();
    let mut cursor = Cursor::new(src);
    let (mut opens_line, mut after_directive) = (true, false);
    while !cursor.at_end() {
        let start = cursor.pos();
        let kind = spell(&mut cursor);
        if kind == DIRECTIVE {
            direct(cursor.since(start), &code, &mut branches);
            (opens_line, after_directive) = (true, true);
        } else if kind == WHITESPACE || kind == COMMENT {
            opens_line |= cursor.since(start).contains(&b'\n');
        } else {
            if branches.iter().any(|branch: &Branch| branch.skips) {
                tokens.push(Token { kind: COMMENT, end: cursor.pos() });
                continue;
            }
            if let (Some(branch), Some(last)) = (branches.last_mut(), code.last()) {
                branch.skips |= std::mem::take(&mut branch.follows) && repeats(last.kind, kind);
                if branch.skips {
                    tokens.push(Token { kind: COMMENT, end: cursor.pos() });
                    continue;
                }
            }
            code.push(Code { kind, index: tokens.len(), opens_line, after_directive, level: level(kind, cursor.since(start)) });
            (opens_line, after_directive) = (false, false);
        }
        tokens.push(Token { kind, end: cursor.pos() });
    }
    let mates = pair(&code);
    let mut shaper = Shaper::new(code, mates);
    shaper.run();
    for &at in &shaper.annotations {
        tokens[shaper.index(at)].kind = ANNOTATION;
    }
    if shaper.marks.is_empty() {
        return tokens;
    }
    let mut marked = Vec::with_capacity(tokens.len() + shaper.marks.len());
    let mut from = 0;
    for &(at, kind) in &shaper.marks {
        let to = shaper.index(at);
        marked.extend_from_slice(&tokens[from.min(to)..to]);
        marked.push(Token { kind, end: marked.last().map_or(0, |token: &Token| token.end) });
        from = to;
    }
    marked.extend_from_slice(&tokens[from..]);
    marked
}

fn pair(code: &[Code]) -> Vec<usize> {
    let mut mates: Vec<usize> = (0..code.len()).collect();
    let mut open: Vec<usize> = Vec::new();
    for (at, token) in code.iter().enumerate() {
        let opening = match token.kind {
            LPAREN | LBRACKET | LBRACE => {
                open.push(at);
                continue;
            }
            RPAREN => LPAREN,
            RBRACKET => LBRACKET,
            RBRACE => LBRACE,
            _ => continue,
        };
        // A brace closes what was left open inside it; a parenthesis never
        // closes a brace.
        while let Some(&last) = open.last() {
            if code[last].kind == opening {
                open.pop();
                (mates[last], mates[at]) = (at, last);
                break;
            }
            if opening != LBRACE {
                break;
            }
            open.pop();
        }
    }
    mates
}
