//! A Swift accessor head with an effect specifier leaves the facts valid.
//!
//! `get async throws {` is a declaration: its words name no value, and what the
//! getter runs belongs to the property. The words were once written in the
//! guard's shorthand (`m:[n:get,n:throws]`) straight into the event list, so
//! every graph holding such a getter was invalid JSON.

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

use facts::Facts;

fn events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.name);
        out.push(' ');
        out.push_str(&symbol.events);
        out.push('\n');
    }
    out
}

fn lexer_events(source: &str) -> String {
    let language = langs::by_content("swift", source.as_bytes()).expect("a Swift row");
    events(&parser::parse(source.as_bytes(), language))
}

const GETTER: &str = "struct S {\n    public var value: Int {\n        get async throws {\n            try await result.get()\n        }\n    }\n}\n";

#[test]
fn a_swift_accessor_head_is_no_value() {
    let events = lexer_events(GETTER);
    assert!(events.contains("value [\"r\",4,[\"c\",0,[\"n\",\"result\"],[]]]"), "the getter's body is not the property's: {events}");
    for word in ["async", "throws", "m:["] {
        assert!(!events.contains(word), "{word} reached the record: {events}");
    }
}
