//! A path read out of a Rust line is source text, not a name the grammar
//! vouched for.
//!
//! `let a\.b { x: y } = z;` (a line inside a raw string, which the recovery
//! scanners still read as a line): the struct-destructuring arm copies the
//! text before the brace as a path atom and used to write it into the event
//! JSON raw, so the backslash reached the file as an invalid JSON escape.
//!
//! What is pinned: every backslash in an event is a JSON escape.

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
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;

fn assert_events_are_valid_json(source: &str) {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
    for symbol in &deep.symbols {
        let mut chars = symbol.events.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                continue;
            }
            let next = chars.next().expect("a backslash is never the last character");
            assert!(
                matches!(next, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' | 'u'),
                "invalid JSON escape \\{next} in {}: {}",
                symbol.name,
                symbol.events
            );
        }
    }
}

#[test]
fn a_destructuring_path_with_a_backslash_stays_valid_json() {
    let source = r##"fn f() {
    let text = r#"
let a\.b { x: y } = z;
"#;
}
"##;
    assert_events_are_valid_json(source);
}
