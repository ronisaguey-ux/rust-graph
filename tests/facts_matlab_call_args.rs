//! MATLAB call arguments are named inside the call.
//!
//! A call was once written as `c(0;recv,[0])`, a placeholder argument, by one of
//! the two readers, while the other wrote the names it read inside the call. The
//! guard scopes a lost call to the calls a merge contains, so every argument name
//! became "a name the lexer read is not in the CST's value".
//!
//! Pinned: the guard pairs a call whose argument is a name, a literal, a nested
//! call or an operator expression.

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

fn no_loss(source: &str) {
    let language = langs::by_content("m", source.as_bytes()).expect("a MATLAB row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Matlab).expect("a MATLAB tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Matlab);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
}

#[test]
fn a_name_argument_survives_the_guard() {
    no_loss("keys = num2cell (keys);\n");
}

#[test]
fn nested_calls_and_literals_survive_the_guard() {
    no_loss("kt = unique (cellfun ('class', keys, \"UniformOutput\", false));\n");
    no_loss("y = outer (inner (w), 12);\n");
    no_loss("s = sum (a .* b);\n");
}

#[test]
fn a_call_continued_on_the_next_line_survives_the_guard() {
    no_loss("errmsg = sprintf (\"%s must be greater\", ...\n                  label, c, numel (bad_idx));\n");
    no_loss("x = foo (a, ...\n         b);\n");
}
