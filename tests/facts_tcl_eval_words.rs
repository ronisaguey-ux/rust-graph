//! Tcl command-word evaluation: right-nested calls, noise/control-head words,
//! and bracket command substitutions following an identifier or call.
//!
//! 1. Right-nested calls (`package require tbcload`, `lappend result $key $value`,
//!    `variable parser ""`) consume the callee name as the call itself without
//!    duplicating `["n", callee]` as a merge sibling.
//! 2. Noise keywords (`if`, `my`, `else`), non-numeric punctuation (`!`, `{`, `}`),
//!    and multi-line braced block bodies do not inject spurious `0` atoms into
//!    merges.
//! 3. A `[...]` substitution immediately following an identifier or call on the
//!    same line (`set initCommands [list $a $b]`, `return [dict keys $tbl]`)
//!    is treated as a subscript in the outer value while keeping inner calls.
//! 4. Leading control keywords (`foreach`, `switch`, `while`, `elseif`, `try`)
//!    are skipped as control introducers, while `catch` still records its call.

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
fn right_nested_command_calls_do_not_duplicate_callee_name() {
    no_loss(
        "package require tbcload\n\
         lappend result $key $value\n\
         variable parser \"\"\n\
         puts stderr \"usage: $argv0\"\n",
    );
}

#[test]
fn noise_and_control_head_words_do_not_pollute_merges() {
    no_loss(
        "my PostponePurge\n\
         if {![info exists initCommands]} {\n\
             set initCommands [list]\n\
         }\n\
         foreach line [split $data \"\\n\"] {\n\
             set fl [lindex [split $line] end]\n\
         }\n\
         switch -- $op {\n\
             add { incr count }\n\
         }\n",
    );
}

#[test]
fn bracket_after_ident_or_call_acts_as_subscript_and_keeps_inner_calls() {
    let src = "set initCommands [list $file $type $cmds]\n\
               return [dict keys $tbl]\n";
    no_loss(src);
    let cst = deep_integration::parse_file(src.as_bytes(), Lang::Tcl).expect("a Tcl tree");
    let deep = deep_facts::extract(src.as_bytes(), &cst, Lang::Tcl);
    let calls: Vec<&str> = deep.symbols.iter().flat_map(|s| s.calls.iter().map(|c| c.path.as_str())).collect();
    assert!(calls.contains(&"dict"), "expected dict call: {calls:?}");
    assert!(calls.contains(&"keys"), "expected keys call: {calls:?}");
    assert!(calls.contains(&"list"), "expected list call: {calls:?}");
}

#[test]
fn catch_command_still_records_call() {
    let src = "if {[catch $cmd err]} {\n    puts $err\n}\n";
    no_loss(src);
    let cst = deep_integration::parse_file(src.as_bytes(), Lang::Tcl).expect("a Tcl tree");
    let deep = deep_facts::extract(src.as_bytes(), &cst, Lang::Tcl);
    let calls: Vec<&str> = deep.symbols.iter().flat_map(|s| s.calls.iter().map(|c| c.path.as_str())).collect();
    assert!(calls.contains(&"catch"), "expected catch call: {calls:?}");
}
