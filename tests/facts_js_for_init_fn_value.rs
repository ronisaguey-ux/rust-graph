//! A JavaScript `for` header whose init declares a function value.
//!
//! corpus45-large f83a6027-tsurlfilter.js (46298 LOC lost) and the minified
//! bundles beside it: `for (var l, d = [...], _loop = function _loop() {…},
//! y = 0; y < g.length; y += 1)`. The header's declaration was formed as one
//! expression, so the lexer's assignment to `f` had no `a` event on its line
//! to pair with and the whole file fell back at the event guard.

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
fn a_for_init_function_value_keeps_its_assignment_event() {
    for source in [
        "function a(g){for (var l, f = function(){return 1;}, y = 0; y < 3; y += 1) ;}\n",
        "function a(g){for (var l, f = function(){}, y = 0; y < 3; y += 1) ;}\n",
        "function a(g){for (var f = function(){}, y = 0; y < 3; y += 1) ;}\n",
        "function a(g){for (var d = [1], _loop = function _loop(){var r = g[y];}, y = 0; y < 3; y += 1) ;}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
