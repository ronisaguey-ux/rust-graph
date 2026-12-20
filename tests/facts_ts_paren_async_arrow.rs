//! A parenthesised arrow assigned to a `const` is one statement to both
//! readers, but they filed its assignment under different symbols: the CST
//! names the arrow after the `const` (`fetchFn`) and keeps the assignment
//! there, while the one-pass reader, which opens no such symbol for a
//! parenthesised arrow, keeps it on the enclosing function. The guard compared
//! the enclosing functions and lost the event.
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

fn lexer_facts(source: &str) -> facts::Facts {
    let language = langs::by_content("ts", source.as_bytes()).expect("a TypeScript row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript)
}

#[test]
fn a_parenthesised_arrow_assignment_is_on_the_statement_scope() {
    let source = include_str!("../fixtures/typescript/dashboard_setup.test.ts");
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep_facts(source), source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}

#[test]
fn a_parenthesised_arrow_assignment_is_minimal() {
    let source = "function setup() {\n  const f = (async (x: number) => {\n    return x;\n  }) as typeof fetch;\n}\n";
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep_facts(source), source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
