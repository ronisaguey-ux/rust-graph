//! A tuple field in an assignment target keeps its receiver.
//!
//! apollo-compiler validation/mod.rs: `self.0.value += 1`. The lexer's path
//! walk stopped at the tuple index, so the statement's target was `.value`
//! while the CST wrote `self.0.value`, and the whole file fell back on
//! DifferentialTargetsDiffer. The source below is that statement reduced to the
//! smallest file that still refuses: a tuple struct whose field is assigned.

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

const SRC: &str = "struct Inner {\n    value: usize,\n}\nstruct T(Inner);\nimpl T {\n    fn inc(&mut self) {\n        self.0.value += 1;\n    }\n}\n";

#[test]
fn a_tuple_field_assignment_keeps_its_receiver() {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let cst = deep_integration::parse_file(SRC.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SRC.as_bytes(), &cst, Lang::Rust);
    let verdict = pipeline::loses_in(&lexer, &deep, SRC);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
