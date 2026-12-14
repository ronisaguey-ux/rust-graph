//! The guard's Haskell fixtures.
//!
//! The one-pass lexer attributes a line inside an instance or class body to
//! the enclosing symbol as a plain expression, while the CST reads it as a
//! declaration of its own. The statement is in both records, but the pool the
//! Haskell augment builds for the line is a flat merge of names: the guard's
//! call comparison (which reads a lexer call against the calls of a merge)
//! found no call carrying the argument and blamed the file. The pool now keeps
//! the names inside one call, so the shapes compare.
//!
//! The fixtures are compiled from the two real readers, not from handwritten
//! `Facts`, so a grammar change moves these tests with it.
#![cfg(all(feature = "deep", feature = "parser"))]

#[path = "../src/facts.rs"]
mod facts;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/langs.rs"]
mod langs;
#[path = "../src/lexer.rs"]
mod lexer;
#[path = "../src/expr.rs"]
mod expr;
#[path = "../src/parser.rs"]
mod parser;
#[path = "../src/index.rs"]
mod index;
#[path = "../src/resolve.rs"]
mod resolve;
#[path = "../src/sha256.rs"]
mod sha256;
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;
#[path = "../src/pipeline.rs"]
mod pipeline;
use pipeline::gate::*;

use deep_integration::Lang;
use facts::Facts;

fn hs_lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("hs", source.as_bytes()).expect("a Haskell row");
    parser::parse(source.as_bytes(), language)
}

fn hs_deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Haskell).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Haskell)
}

/// `instance C Int where` is a header to the CST and a juxtaposed call to the
/// one-pass lexer: the names are all on the line, so the guard must pair them
/// instead of falling back.
#[test]
fn a_haskell_instance_header_is_not_a_lost_call() {
    let source = "module A where\n\nclass C a where\n  c :: a -> Int\n\ninstance C Int where\n  c x = x\n\nf x = c x\n";
    let verdict = pipeline::loses(&hs_lexer_facts(source), &hs_deep_facts(source));
    assert!(!verdict.lost(), "{verdict:?}");
}

/// The control: a file the two readers agree on is not a fallback.
#[test]
fn haskell_agreement_is_neither_a_loss_nor_an_acceptance() {
    let source = "module A where\n\nf x = x + 1\n";
    let verdict = pipeline::loses(&hs_lexer_facts(source), &hs_deep_facts(source));
    assert!(!verdict.lost(), "{verdict:?}");
    assert_eq!(verdict.accepted(), pipeline::Accepted::default());
}
