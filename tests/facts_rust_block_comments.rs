//! A Rust block comment nests.
//!
//! `/*! … src/**/foo.rs … */` holds an inner `/*` … `*/` (the glob in a
//! crate doc), so it closes at the LAST `*/`. Without nesting the lexer ended
//! the doc at the glob and read the doc's code example as code: ripgrep's
//! globset/src/lib.rs lost `call glob.is_match` that the CST rightly never
//! wrote.
//!
//! What is pinned is that no line inside the comment carries an event or a
//! call on either side, and the function after the comment is still read.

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

const DOC: &str = "/*!\nx `src/**/foo.rs`\n\n```\nlet glob = f();\nassert!(glob.is_match(\"foo.rs\"));\n```\n*/\n\nfn main() { g(); }\n";

#[test]
fn rust_block_comment_closes_at_its_last_marker() {
    let (lexer, deep) = both(DOC);
    for line in 2..=8u32 {
        for marker in ["x", "a", "c"] {
            let row = format!("[\"{marker}\",{line},");
            assert!(!lexer.contains(&row), "comment line {line} was read as code by the lexer: {lexer}");
            assert!(!deep.contains(&row), "comment line {line} was read as code by the cst: {deep}");
        }
    }
    assert!(!lexer.contains("is_match") && !lexer.contains("glob"), "the doc example was read as code: {lexer}");
    assert!(lexer.contains("main"), "the function after the comment was not read: {lexer}");
    assert!(deep.contains("main"), "the cst did not read the function: {deep}");
}
