//! Elm calls: the argument a call reads stays inside the call.
//!
//! `onPress (Pick msg)` hands `msg` to a call that stands in a call. The guard
//! looks for a name the lexer has in a call among the calls of the CST's value,
//! so a CST that wrote `msg` beside the call would lose it. A type is no call:
//! `Placeholder (List msg)` makes a value of a type, and hands on nothing.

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
    let source = "module A exposing (..)\n\nbutton msg =\n    onPress (Pick msg)\n";
    let lexer = lexer_facts(source);
    let deep = deep_facts(source);

    // The pinned construct: the call that reads `msg` carries it as an argument
    // (the call table's numbering is not the fact, the name inside the call is).
    for (reader, facts) in [("lexer", &lexer), ("deep", &deep)] {
        let events = all_events(facts);
        assert!(events.contains(r#"[["n","msg"]]"#), "{reader}: the call around msg: {events}");
    }
    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "the argument name is inside the call: {verdict:?}");
}

#[test]
fn an_elm_type_is_no_call() {
    let source = "module A exposing (..)\n\ntype Placeholder msg\n    = Placeholder (List (Attribute msg)) (Element msg)\n";
    for facts in [lexer_facts(source), deep_facts(source)] {
        let events = all_events(&facts);
        assert!(!events.contains("msg") && !events.contains(r#"["c","#), "{events}");
    }
}
