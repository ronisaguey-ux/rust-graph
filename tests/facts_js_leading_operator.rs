//! A JavaScript line that opens with a binary operator continues the
//! expression above.
//!
//! The lexer ends a statement at a newline, so an operator written at the start
//! of the next line used to become the head of a statement of its own. The CST
//! keeps the expression and stamps its operands where they are written, so the
//! guard pairs the expression that starts on the first line. `next_starts_with_ternary`
//! already knew the symbolic operators; these are the word operators and the
//! comma, each pinned with one multi-line chain.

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

use pipeline::gate::*;

use deep_integration::Lang;
use facts::Facts;

fn both(source: &str) -> (Facts, Facts) {
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    (lexer, deep)
}

fn one_chain(source: &str) {
    let (lexer, deep) = both(source);
    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "{source}: {verdict:?}");
}

#[test]
fn js_in_operator_opens_a_continuation_line() {
    one_chain("function f(a, b) {\n  return a\n    in b;\n}\n");
}

#[test]
fn js_instanceof_operator_opens_a_continuation_line() {
    one_chain("function f(a, b) {\n  return a\n    instanceof b;\n}\n");
}

#[test]
fn js_comma_opens_a_continuation_line() {
    one_chain("function f() {\n  const a = 1\n    , b = 2\n    , c = 3;\n  return a;\n}\n");
}

#[test]
fn js_name_starting_with_in_still_starts_a_statement() {
    let (lexer, _) = both("function g() {\n  foo()\n  index();\n}\n");
    let events: String = lexer.symbols.iter().map(|symbol| symbol.events.as_str()).collect();
    assert!(events.contains("[\"x\",3,"), "the lexer swallowed the statement on line 3: {events}");
}
