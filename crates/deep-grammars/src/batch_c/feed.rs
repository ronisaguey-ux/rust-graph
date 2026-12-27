//! Hands out the tokens of a file that was read as a whole before its parse.
//!
//! C and C++ decide what a word is from the tokens around it, so they read a
//! file once, put marks without bytes among its tokens, and then give the
//! tokens to the lexer driver one by one.

use crate::deep::lexer::Cursor;
use crate::deep::syntax::{Kind, UNKNOWN};

/// A token and where it ends. A mark ends where it begins.
#[derive(Clone, Copy)]
pub(super) struct Token {
    pub kind: Kind,
    pub end: usize,
}

/// The tokens of the file being lexed. A file is lexed in one pass from its
/// first byte, where it is read anew.
pub(super) struct Feed {
    all: Vec<Token>,
    /// The index of the token that is handed out next.
    next: usize,
    /// The marks before the first token have been announced.
    opening: bool,
}

impl Feed {
    pub const fn new() -> Self {
        Feed { all: Vec::new(), next: 0, opening: false }
    }

    /// How many marks come next, where the file has been read up to `end`.
    fn marks(&self, end: usize) -> usize {
        self.all[self.next..].iter().take_while(|token| token.end == end).count()
    }

    /// The step of a lexer whose files `shape` turns into tokens.
    pub fn step(&mut self, c: &mut Cursor, shape: impl Fn(&[u8]) -> Vec<Token>) -> Kind {
        if c.pos() == 0 && c.previous() == UNKNOWN && !std::mem::take(&mut self.opening) {
            *self = Feed { all: shape(c.source()), next: 0, opening: false };
            let marks = self.marks(0);
            if marks > 0 {
                self.opening = true;
                c.owe(marks);
                return UNKNOWN;
            }
        }
        let Some(token) = self.all.get(self.next).copied() else { return UNKNOWN };
        self.next += 1;
        c.bump_n(token.end - c.pos());
        c.owe(self.marks(token.end));
        token.kind
    }
}
