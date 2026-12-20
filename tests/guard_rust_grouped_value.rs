//! FRCE reason 51 (DifferentialNameValue) on Rust: a parenthesized value.
//!
//! This grammar writes `(1)` as a `tuple_expression` with one item and no
//! comma. Read as a tuple (`t:[0]`) a method call on it had no name for its
//! receiver, so the guard dropped the call's argument and the lexer's `u` in
//! `(1).contains(&u)` counted as lost. The fixture is the shape reduced from
//! the corpus file that reported it (src/Gopurs/Cache/Wire.rs, 1352 LOC): the
//! first condition of a multi-line `if`, where the receiver is a range of
//! literals and every conjunct's names sit beside the call in the CST's merge.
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

fn lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Rust)
}

fn assert_no_loss(source: &str, what: &str) {
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep_facts(source), source);
    assert!(!verdict.lost(), "{what}: the guard lost {:?}: {}", verdict.why(), verdict.detail());
}

#[test]
fn a_grouped_literal_receiver_keeps_the_calls_argument() {
    // `(1)` groups one literal; it is not a tuple, and the call on it is
    // `contains(&u)`, whose argument the lexer read as `u`.
    assert_no_loss("fn f(u: u16) {\n    if (1).contains(&u) {\n        g();\n    }\n}\n", "grouped literal");
}

#[test]
fn a_multiline_condition_keeps_every_conjuncts_name() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/rust/grouped_value.rs");
    let source = std::fs::read_to_string(path).expect("the fixture");
    assert_no_loss(&source, "grouped_value.rs");
}
