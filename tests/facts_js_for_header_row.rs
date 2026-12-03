//! A JavaScript `for` header is one statement to the lexer, on any line.
//!
//! corpus45-large craw_background.js / jquery.flot.js / index-*.iife.js /
//! component-review.js: `for(var f=1;f<a.length;f++){` inside one function
//! of a minified line. The lexer writes the header as one flat merge, the
//! init's binder, the condition's names and `0` for the update; the CST
//! wrote the condition alone and dropped the update's `0`. A multi-line file
//! passed only because a line-scan row covered it, and on a line with two
//! functions that row went to the other function.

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
fn a_for_header_on_a_minified_line_pairs_with_the_lexer() {
    for source in [
        "d=function(){for(;H<J.length;++H){}};G=function(){};\n",
        "d=function(){for(var f=1;f<a.length;f++){g(f)}};G=function(){};\n",
        "d=function(){for(f=0;f<a.length&&b;f++){}};G=function(){};\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
