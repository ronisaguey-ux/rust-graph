//! A block used as the right side of `&&` keeps the value of its tail.
//!
//! mermin src/runtime/commands/bpf.rs:171:
//! `let bpf_fs_writable = use_tcx && { … test_result.is_some() };`. The lexer
//! read the whole `&&` value, calls included; the CST wrote only the merge of
//! the string path literal inside the block, so the guard lost `use_tcx`,
//! `test_result` and the calls on them and the file fell back (573 LOC).
//! The fixture is that statement with its surrounding block, and the guard is
//! the assertion: a block value that loses its tail is a fallback, not a
//! silent difference.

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

#[allow(unused_imports)]
use pipeline::gate::*;

use deep_integration::Lang;

const SRC: &str = include_str!("fixtures/mermin_bpf_171.rs");

#[test]
fn rust_and_block_value_keeps_its_call() {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let cst = deep_integration::parse_file(SRC.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SRC.as_bytes(), &cst, Lang::Rust);
    let verdict = pipeline::loses_in(&lexer, &deep, SRC);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
