//! A `require` whose path the program builds from a string and more.
//!
//! browserslist node.js: `require("caniuse-lite/data/regions/" + n + ".js")`.
//! The string is only the first operand of a concatenation, and the CST records
//! no import for a path it cannot state; the lexer took the first string as the
//! module and recorded an import the CST never has.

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
fn a_built_require_path_is_no_import() {
    for source in [
        "function loadCountry(usage, country) {\n  var data = require(\"caniuse-lite/data/regions/\" + country + \".js\");\n  return usage(data);\n}\n",
        "function load(n) {\n  return require('./lib/' + n);\n}\n",
        "const fs = require('fs');\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
