//! A raw string's inner quotes do not end it, in the CST reader's line scan.
//!
//! impeccable's hook_tests.rs: `r#"{"value":"\"Inter\"", …}"#`. `augment_rust`
//! toggled its string state on every `"`, so a raw string holding an odd
//! number of quotes and then `/*` opened a block comment that never closed,
//! and no line after it was recovered: `let capped = (0..9).map(…).collect();`
//! lost its chain and the file fell back.
//!
//! What is pinned: the guard keeps the chain after each raw-string spelling.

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
fn rust_raw_string_quotes_do_not_open_a_comment() {
    for literal in [r##"r#""/*"#"##, r##"r#"""/*"#"##, r##"r#"a"""/*"#"##, r##"br#""/*"#"##] {
        let source = format!("fn t() {{\n    w({literal});\n    let capped = (0..9).map(|i| f(i)).collect();\n}}\n");
        let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{literal}: {}", verdict.detail());
    }
}
