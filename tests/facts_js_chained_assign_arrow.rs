//! A chain of plain names assigned one arrow names the arrow after the
//! innermost target.
//!
//! corpus45-large bindings_main.js (emscripten): `out = err = x => { has =
//! true; };`. Read from the first `=`, the right side began with `err =`, so
//! the lexer opened no function and filed `has = true` under the enclosing
//! symbol, while the CST files it under the arrow it names `err`.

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
fn a_chained_assignment_names_its_arrow_after_the_innermost_target() {
    for head in ["out = err = x => {", "out = err = (x) => {"] {
        let source = format!("function check() {{\n  var has = false;\n  {head}\n    has = true;\n  }};\n  return has;\n}}\n");
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        assert!(lexer.symbols.iter().any(|symbol| symbol.name == "err"), "{head}: the lexer named no arrow");
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{head}: {}", verdict.detail());
    }
}
