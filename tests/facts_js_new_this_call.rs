//! `new this` with no argument list is a constructor call.
//!
//! xregexp.min.js: `v=t?new this(x):C(x);…v=t?new this:[]`. The lexer records
//! the bare `new this` as a call named `this`; the CST walk has no callee
//! text for it, and augment_js only read `this(`.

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

#[test]
fn a_bare_new_this_is_a_constructor_call() {
    let source = "var s=\"</div>\";function f(u){var t=b(u);if(t<x){var v=t?new this(u):C(u);var w=t?new this:[];}return v}\n";
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
