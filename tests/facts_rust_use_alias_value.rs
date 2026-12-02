//! `use X as Y;` folded into a block's value keeps its alias.
//!
//! actix-web src/resource.rs: `Resource { default: boxed::factory(fn_service(
//! |req| async { use crate::HttpMessage as _; … })) }`. The CST read the use
//! clause inside the folded `async` body as its path alone, the lexer as path
//! and alias, so the struct literal's value lost `_` and the file fell back.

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
fn rust_use_alias_in_a_value_keeps_the_alias() {
    for alias in ["as _", "as H", ""] {
        let source = format!("fn new() -> Resource {{\n    Resource {{\n        default: boxed(|req: S| async {{\n            use crate::HttpMessage {alias};\n            let allowed = req.extensions();\n        }}),\n    }}\n}}\n");
        let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{alias:?}: {}", verdict.detail());
    }
}
