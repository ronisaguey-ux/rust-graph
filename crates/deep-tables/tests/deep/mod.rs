//! The shared parser runtime and the hand-written JSON lexer, re-exported under
//! the names this crate's equivalence test expects. `deep-rt` is the old lexer,
//! pairs, syntax, tree and JSON reference; the equivalence test compares its
//! tables path against that same runtime, so neither side may be a copy.

pub use deep_rt::{budget, json, lexer, pairs, parser, syntax, tree};

/// `json::lex` is the lexical reference for the recursive grammar.
pub fn lex(cursor: &mut lexer::Cursor) -> syntax::Kind {
    json::lex(cursor)
}