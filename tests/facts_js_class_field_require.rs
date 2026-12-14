//! A class field initialised from a `require`.
//!
//! node lib/internal/modules/esm/hooks.js:109: `#chains = { load: [{ fn:
//! require('internal/modules/esm/load').defaultLoad }] }`. The lexer files the
//! import under the field's name, `#` included, as it does for `x = require(…)`;
//! the CST read the field as a plain assignment and recorded no import.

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
fn a_field_require_is_an_import_of_the_field() {
    for (source, alias) in [
        ("class Hooks {\n  #chains = {\n    load: [\n      { fn: require('internal/modules/esm/load').defaultLoad },\n    ],\n  };\n}\n", "#chains"),
        ("class H {\n  #p = require('m').d;\n}\n", "#p"),
        ("class H {\n  c = require('m');\n}\n", "c"),
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        assert!(deep.imports.iter().any(|import| import.alias == alias), "{source}: no {alias} import in {:?}", deep.imports);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
