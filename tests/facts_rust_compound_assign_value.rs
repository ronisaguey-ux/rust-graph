//! `x += y` folded into a block's value keeps its right side.
//!
//! hyper tests/server.rs: `tokio::spawn(async move { … while received < 1024 {
//! received += bytes.len(); } … })`. The CST read a compound assignment inside
//! a value as its target alone, so the spawn's value lost `bytes` while the
//! lexer's had it, and the file fell back. A right side that is a bare
//! constant (`+= 1`) still reads as the target.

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

const SRC: &str = "fn t() {\n    let h = tokio::spawn(async move {\n        let (response, mut send_stream) = h2.send_request(request, false).unwrap();\n        while received < 1024 {\n            received += bytes.len();\n        }\n        n += 1;\n    });\n}\n";

#[test]
fn rust_compound_assignment_in_a_value_keeps_its_right_side() {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let cst = deep_integration::parse_file(SRC.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SRC.as_bytes(), &cst, Lang::Rust);
    let verdict = pipeline::loses_in(&lexer, &deep, SRC);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
