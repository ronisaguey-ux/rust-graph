//! `new.target` read as a name.
//!
//! node lib/internal/util.js:192: `return ReflectConstruct(fn, args, new.target)`.
//! The lexer dropped `new` as an operator keyword and kept a bare `target`; the
//! CST names the meta-property `new.target`, so the name the lexer read was
//! not in the CST's value and the file fell back.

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
fn new_target_keeps_its_receiver() {
    for source in [
        "function deprecated(...args) {\n  if (new.target) {\n    return ReflectConstruct(fn, args, new.target);\n  }\n  return ReflectApply(fn, this, args);\n}\n",
        // A constructor call keeps its callee either way.
        "function make() {\n  const a = new Fab;\n  return new Foo(a);\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
