//! Tcl assignment target extraction with a single `:` before `=`.
//!
//! Tcl has no `name: type = value` annotation syntax. In `target_path`,
//! cutting at depth-0 `:` turned prose inside a continued C comment inside
//! a `critcl::ccommand` body (`crc32c.tcl`: `* Do not use C longs here: ...`
//! followed by `int r = TCL_OK;`) into a bogus target `["here"]` while the
//! deep reader emitted `["r"]`.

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
fn critcl_comment_colon_does_not_steal_assignment_target() {
    no_loss(
        "namespace eval ::crc {\n    critcl::ccommand Crc32_c {dummy interp objc objv} {\n        /*\n         * ::crc::Crc32_tcl.\n         *\n         * Do not use C longs here: they are only 32 bits on Windows.\n         */\n        int r = TCL_OK;\n    }\n}\n",
    );
}

#[test]
fn colon_prose_before_tcl_assignment_uses_lhs_before_equals() {
    let src = "critcl::ccommand f {interp} {\n    /* note: example */\n    int count = 0;\n}\n";
    let language = langs::by_content("tcl", src.as_bytes()).expect("a Tcl row");
    let lexer = parser::parse(src.as_bytes(), language);
    let assign_targets: Vec<&str> = lexer
        .symbols
        .iter()
        .flat_map(|s| s.events.split("],[\""))
        .filter(|e| e.starts_with("\"a\"") || e.starts_with("a\""))
        .collect();
    let all_events: String = lexer.symbols.iter().map(|s| s.events.as_str()).collect();
    assert!(!all_events.contains("[\"note\"]"), "colon word became target: {all_events}");
    assert!(all_events.contains("[\"count\"]"), "real target missing: {all_events} ({assign_targets:?})");
}
