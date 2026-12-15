//! A require bound inside minified code takes no run of code as its alias.
//!
//! corpus45-large ammo.js / ammo.wasm.js: `if(d)return c?d:d.toString();
//! na||(na=require("fs"));`. augment_js's line scan took the last
//! whitespace-separated word before `=` as the alias, which here is
//! `c?d:d.toString();na||(na`; the import then counted as bound, so the
//! unbound row was filed as a module import and the lexer's star import of
//! `fs` had no partner.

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
fn a_minified_require_takes_no_code_run_as_its_alias() {
    let source = "var na,oa;\nfunction la(a,c){var d=pa(a);if(d)return c?d:d.toString();na||(na=require(\"fs\"));oa||(oa=require(\"path\"));return a}\n";
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    assert!(deep.imports.iter().all(|import| !import.alias.contains('(')), "an alias holds code");
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}

#[test]
fn a_minified_require_after_an_object_takes_the_trailing_name() {
    // select2.full.min.js: `…}}(),t=e.require("jquery.select2")`. The braces
    // before the assignment belong to an earlier expression, and the alias is
    // the name just before `=`, not the object's keys.
    let source = "var x={a:1},t=e.require(\"jquery.select2\");\n";
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
