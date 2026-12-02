//! A brace-delimited macro call ends its statement in Rust.
//!
//! core's ops/arith.rs and ops/bit.rs: `add_impl! { usize u8 … }` then
//! `pub trait Sub<Rhs = Self> {`. The macro call needs no `;`, but the lexer
//! kept the statement open, folded the trait header into it and read
//! `Rhs = Self` as an assignment on the macro's line, which the CST never
//! wrote, so the file fell back.
//!
//! What is pinned is that the lexer writes no assignment to `Rhs`.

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

const SRC: &str = "add_impl! { usize u8 }\n\npub trait Sub<Rhs = Self> {\n    type Output;\n}\n";

#[test]
fn rust_brace_macro_call_ends_its_statement() {
    let (lexer, deep) = both(SRC);
    assert!(!lexer.contains("\"Rhs\""), "the lexer read the trait's default as an assignment: {lexer}");
    assert!(!deep.contains("\"Rhs\""), "the cst wrote an assignment to the default: {deep}");
}
