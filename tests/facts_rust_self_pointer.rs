//! A Rust `Self` inside a pointer type is the type's name.
//!
//! rayon's registry.rs: `addr: self as *const Self as usize`. `Self` is a
//! keyword token in the grammar, and the pointer-type arm skipped keyword
//! tokens, so the CST wrote `*const Self` as the constant while it wrote
//! `*const Foo` as `Foo`. The lexer reads both as the type's name, so the
//! struct literal disagreed and the file fell back.
//!
//! What is pinned is that the CST writes `Self` in the cast's value.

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

fn events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.name);
        out.push(' ');
        out.push_str(&symbol.events);
        out.push('\n');
    }
    out
}

fn both(source: &str) -> (String, String) {
    let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
    (events(&lexer), events(&deep))
}

const SRC: &str = "struct R;\nimpl R {\n    fn id(&self, x: u8) -> Id {\n        Id {\n            addr: x as *const Self as usize,\n        }\n    }\n}\n";

#[test]
fn rust_self_in_a_pointer_type_is_a_name() {
    let (lexer, deep) = both(SRC);
    assert!(deep.contains("\"Self\""), "the cst dropped `Self` from the pointer type: {deep}");
    assert!(lexer.contains("\"Self\""), "the lexer did not read `Self`: {lexer}");
}
