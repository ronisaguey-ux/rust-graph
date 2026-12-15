//! Elm calls: the argument a call reads stays inside the call.
//!
//! The Elm deep reader is line-shaped: it writes a statement as a merge of
//! the names on its line, and its calls are placeholders (`c(0;[0])`) unless
//! the argument is captured. The guard scopes a lexer `c:` value to the call
//! atoms of a deep merge, so a placeholder-only call drops every argument
//! name the merge carries beside it: `type Placeholder msg = Placeholder
//! (List (Attribute msg)) (Element msg)` is `c(0;[c(0;[c(0;[n:msg])])])` to the
//! lexer and a merge without a call around `msg` to the CST.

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

use pipeline::gate::*;

use deep_integration::Lang;
use facts::Facts;

fn lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("elm", source.as_bytes()).expect("an Elm row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Elm).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Elm)
}

fn all_events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.events);
    }
    out
}

#[test]
fn an_elm_call_argument_is_inside_the_cst_call() {
    let source = "module A exposing (..)
\ntype Placeholder msg\n    = Placeholder (List (Attribute msg)) (Element msg)\n";
    let lexer = lexer_facts(source);
    let deep = deep_facts(source);

    // Preconditions, in the readers' own event JSON: the lexer files the
    // type application as a call, the CST files the line as a merge.
    assert!(all_events(&lexer).contains(r#"["c",0,0,"#), "lexer call: {}", all_events(&lexer));
    assert!(all_events(&deep).contains(r#"["m",["#), "deep merge: {}", all_events(&deep));
    // The pinned construct: the call that reads `msg` carries it as an argument
    // (the call table's numbering is not the fact, the name inside the call is).
    assert!(
        all_events(&deep).contains(r#"[0,["n","msg"]]"#),
        "the call around msg: {}",
        all_events(&deep)
    );

    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "the argument name is inside the call: {verdict:?}");
}
