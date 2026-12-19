//! Tcl command words: a bare word and a bracket subcommand.
//!
//! The reference lexer right-nests command words (`docs/X-EVENT-NESTING.md`
//! 3.2): a word becomes a call only when the next word on the line is a value.
//! The deep reader must file the same calls for a bare-word command and for a
//! subcommand read out of brackets.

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
    let language = langs::by_content("tcl", source.as_bytes()).expect("a Tcl row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Tcl).expect("a Tcl tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Tcl);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
}

#[test]
fn a_bare_word_command() {
    no_loss("set x 1\nfoo\n");
}

#[test]
fn a_bare_word_command_with_an_argument() {
    no_loss("set x 1\nfoo $x\n");
}

#[test]
fn a_bracket_subcommand() {
    no_loss("set x 1\nset y [foo bar]\n");
}

#[test]
fn a_bracket_subcommand_alone() {
    no_loss("set x 1\n[foo bar]\n");
}

#[test]
fn a_bare_word_in_a_bracket_argument() {
    no_loss("set x 1\nfoo [bar]\n");
}
