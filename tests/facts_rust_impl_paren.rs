//! An impl for a parenthesised trait object is a class, not a function.
//!
//! hyper's decode.rs: `impl MemRead for &mut (dyn Read + Unpin) {`. The impl
//! head skipped the borrow and stopped at `(`, which names no type, so no
//! class opened and the function rule read `mut (…) {` as a function called
//! `mut`, a symbol the CST never writes.
//!
//! What is pinned is that the lexer writes no symbol called `mut`.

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

const SRC: &str = "trait M { fn r(&mut self); }\nimpl M for &mut (dyn Read + Unpin) {\n    fn r(&mut self) {\n        g();\n    }\n}\n";

#[test]
fn rust_impl_for_a_parenthesised_trait_object_is_a_class() {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let names: Vec<&str> = lexer.symbols.iter().map(|s| s.name.as_str()).collect();
    assert!(!names.contains(&"mut"), "the lexer opened a symbol called `mut`: {names:?}");
    let (_, deep) = both(SRC);
    assert!(deep.contains("Unpin"), "the cst no longer names the block: {deep}");
}
