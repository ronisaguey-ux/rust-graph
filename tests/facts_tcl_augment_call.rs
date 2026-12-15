//! A proc nested in an if brace keeps the names on its own lines.
//!
//! autoexecok.tcl: the lexer reads the nested proc's lines as module events,
//! but the CST files them under the proc. The augment_tcl rows are merges,
//! and the guard scopes a merge-deep value to the names inside its calls when
//! the lexer value is a call, so names sitting loose in the merge did not
//! cover them.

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
fn a_proc_nested_in_an_if_brace_keeps_its_lines() {
    no_loss("if {$tcl_platform(platform) eq \"windows\"} {\n    proc auto_execok arg {\n        global env tcl_platform\n        const name $arg\n        set shellBuiltins [list assoc call cd]\n        if {[info exists env(PATHEXT)]} {\n            set execExtensions [split \"$env(PATHEXT)\" \";\"]\n        }\n        return $name\n    }\n}\n");
}
