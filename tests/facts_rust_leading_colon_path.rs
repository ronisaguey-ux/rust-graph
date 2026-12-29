//! Leading `::` on a Rust scoped path matches the lexer's spelling without a leading dot.
//!
//! ripgrep crates/searcher/src/testutil.rs:
//! `self.filter = Some(::regex::Regex::new(pattern).unwrap());`
//! The CST reader replaced `::` with `.` without stripping the leading root
//! separator, emitting `.regex.Regex` while the lexer emitted `regex.Regex`.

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
fn rust_leading_colon_scoped_path_drops_leading_dot() {
    let cases = [
        "impl T {\n    fn filter(&mut self, pattern: &str) {\n        self.filter = Some(::regex::Regex::new(pattern).unwrap());\n    }\n}\n",
        "fn make() {\n    let m = ::std::collections::HashMap::new();\n}\n",
        "fn opt() {\n    let o = ::core::option::Option::<i32>::None;\n}\n",
    ];
    for source in cases {
        let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
    }
}
