//! `break (a, b)` carries a tuple, it does not call `break`.
//!
//! tokio fs/file.rs: `break (Operation::Read(Err(e)), buf);`. The one-pass
//! reader took the parenthesised value for arguments and filed a call to
//! `break` the CST never writes, so the file fell back. `break a(x)` already
//! read as the name and the call.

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
fn rust_break_with_a_tuple_value_is_not_a_call() {
    for statement in ["break (a(x), b);", "break (a, b);", "break a(x);"] {
        let source = format!("fn f() -> u8 {{\n    loop {{\n        {statement}\n    }}\n}}\n");
        let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
        let lexer = parser::parse(source.as_bytes(), language);
        for symbol in &lexer.symbols {
            assert!(symbol.calls.iter().all(|call| call.path != "break"), "{statement}: the lexer called `break`");
        }
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{statement}: {}", verdict.detail());
    }
}

#[test]
fn rust_labelled_break_with_a_tuple_value_is_not_a_call() {
    for statement in ["break 'outer (a(x), b);", "break 'outer (a, b);", "break 'outer a(x);"] {
        let source = format!("fn f() -> u8 {{\n    'outer: loop {{\n        {statement}\n    }}\n}}\n");
        let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
        let lexer = parser::parse(source.as_bytes(), language);
        for symbol in &lexer.symbols {
            assert!(symbol.calls.iter().all(|call| call.path != "outer"), "{statement}: the lexer called the label");
        }
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{statement}: {}", verdict.detail());
    }
}
