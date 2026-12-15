//! A field declaration with no initializer keeps its names.
//!
//! `String label` and `private final Transformer transform` are statements to
//! the one-pass reader: it writes an `x` event naming the identifiers on the
//! line. The Groovy walk read `field_or_method` only for its initializer, so a
//! bare declaration wrote no event and the file fell back.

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
    let language = langs::by_content("groovy", source.as_bytes()).expect("a Groovy row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Groovy).expect("a Groovy tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Groovy);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
}

#[test]
fn a_field_without_an_initializer_keeps_its_type_and_name() {
    // Before the fix the guard fell back on this file: the lexer wrote
    // `x` = m:[n:String,n:name] at line 2 and m:[n:int,n:count] at line 3 and
    // the walk wrote nothing for either declaration.
    no_loss("class Store {\n    String name\n    int count\n\n    def add(item) {\n        count = count + 1\n        return item\n    }\n}\n");
}
