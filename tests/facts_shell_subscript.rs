//! `arr[i]=value` in a Shell `simple_command`.
//!
//! ohmyzsh brackets-highlighter.zsh: `levelpos[$pos]=$((++level))`. The
//! grammar splits the subscript into a word ending at `[`, the pieces of the
//! index and the word `]=` that opens the value, so the command looked like a
//! plain call and the assignment the one-pass lexer records was lost — every
//! later event on that line was then paired against the whole-line form the
//! CST wrote instead.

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
    let language = langs::by_content("sh", source.as_bytes()).expect("a Shell row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Shell).expect("a Shell tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Shell);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
}

#[test]
fn a_subscripted_assignment_is_an_assignment() {
    no_loss("f() {\n  levelpos[$pos]=1\n}\n");
    no_loss("f() {\n  levelpos[$pos]=$other\n}\n");
    no_loss("f() {\n  levelpos[$pos]=$((++level))\n}\n");
    no_loss("f() {\n  matching[$matchingpos]=$pos\n}\n");
}

#[test]
fn a_subscripted_assignment_inside_a_case_arm_keeps_its_value() {
    // The shape brackets-highlighter.zsh has: two assignments in one arm, and
    // arithmetic tests after the loop.
    let source = "f() {\n  local -A levelpos lastoflevel matching\n  for char in a b; do\n    case $char in\n      x)\n        levelpos[$pos]=$((++level))\n        lastoflevel[$level]=$pos\n        ;;\n    esac\n  done\n  if (( $+levelpos[$pos] )) && (( $+matching[$pos] )); then\n    local -i otherpos=$matching[$pos]\n    g $otherpos\n  fi\n}\n";
    no_loss(source);
}

/// `lib$package` is one word and runs no `lib`.
#[test]
fn a_part_of_a_word_is_no_command() {
    no_loss("f() {\n  for package in a b; do\n    test -f lib$package && x=lib\"$package\"\n  done\n}\n");
    no_loss("name=lib$package\n");
}
