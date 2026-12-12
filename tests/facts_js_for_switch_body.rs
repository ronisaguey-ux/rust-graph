//! A braceless loop or condition whose body is a `switch`.
//!
//! @rolldown/pluginutils dist/index.js:143 (and its .cjs and minified builds):
//! `for (const e of expr) switch (e.kind) {`. The JavaScript peel split a
//! loop header from a braceless `if`/`for`/`while` body, not from a `switch`,
//! so the subject merged into the binding (`m:[n:expr,n:e.kind]`) where the CST
//! writes the binding and the subject as two events.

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
fn a_switch_body_is_not_part_of_the_loop_header() {
    for source in [
        "function h(expr) {\n  for (const e of expr) switch (e.kind) {\n    case 1: break;\n  }\n}\n",
        "function h(expr) {\n  while (expr) switch (e.kind) {\n    case 1: break;\n  }\n}\n",
        "function h(expr) {\n  if (expr) switch (e.kind) {\n    case 1: break;\n  }\n}\n",
        // The bodies that were already peeled.
        "function h(expr) {\n  for (const e of expr) if (e.kind) {\n    g(e);\n  }\n}\n",
        "function h(expr) {\n  for (const e of expr) while (e.kind) {\n    g(e);\n  }\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
