//! `struct` inside a Rust macro's token tree is a keyword, not a value.
//!
//! core slice/iter.rs: `iterator! {struct IterMut -> *mut T, …}`. The one-pass
//! reader keeps `struct` as a word of the tree and the CST, which names the
//! tree's identifiers, does not; no value is called `struct`, so the guard
//! treats it as the keyword it is, as it already does for `fn`.
//!
//! What is pinned: the guard keeps the macro's line.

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

const SRC: &str = "fn f() {\n    iterator! {struct IterMut -> *mut T, mut, {mut}, as_mut, {}};\n    g(1);\n}\n";

fn readers() -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let cst = deep_integration::parse_file(SRC.as_bytes(), Lang::Rust).expect("a Rust tree");
    (lexer, deep_facts::extract(SRC.as_bytes(), &cst, Lang::Rust))
}

#[test]
fn rust_struct_in_a_macro_tree_is_a_keyword() {
    let (lexer, deep) = readers();
    let verdict = pipeline::loses_in(&lexer, &deep, SRC);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
