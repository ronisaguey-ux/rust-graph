//! A named argument whose value is a boolean literal.
//!
//! flutter's icons.dart writes every icon as
//! `static const IconData left_chevron = IconData(0x0, fontFamily: 'MaterialIcons', matchTextDirection: true);`
//! The one-pass lexer reads `true` as the name `true`; the CST's argument form
//! wrote the constant 0, so the name was missing from the record and every
//! IconData constant in the file fell back.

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

fn records(source: &str) -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("dart", source.as_bytes()).expect("a Dart row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Dart).expect("a Dart tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Dart);
    (lexer, deep)
}

#[test]
fn a_named_boolean_argument_is_the_literal_name() {
    let source = "class A {\n  static const int x = f(0, matchTextDirection: true, cacheExtent: false);\n}\n";
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    let file = deep.symbols.iter().find(|row| row.name.is_empty()).expect("the file symbol");
    assert!(file.events.contains(r#"["k","matchTextDirection",["n","true"]]"#), "{}", file.events);
    assert!(file.events.contains(r#"["k","cacheExtent",["n","false"]]"#), "{}", file.events);
}