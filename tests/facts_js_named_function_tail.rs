//! A named function expression whose statement goes on past its `}`.
//!
//! node lib/internal/streams/operators.js:92: `return async function* map() {
//! … }.call(this);`. The lexer kept the enclosing statement only for an
//! anonymous function expression, so the `.call(this)` tail of a named one
//! became an `x` event on the closing line, where the CST writes one `r` with
//! the call on the line the statement starts.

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
fn a_named_function_expression_keeps_its_tail() {
    for source in [
        "function g() {\n  return function m() {\n    a();\n  }.call(this);\n}\n",
        "function g() {\n  return async function* map() {\n    yield 1;\n  }.call(this);\n}\n",
        "function g() {\n  const v = function m() {\n    a();\n  }.call(this);\n  return v;\n}\n",
        // Without a tail the statement ends at the brace, as before.
        "function g() {\n  return function m() {\n    a();\n  };\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        assert!(lexer.symbols.iter().any(|symbol| symbol.name == "m" || symbol.name == "map"), "{source}: the function keeps its own name");
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
