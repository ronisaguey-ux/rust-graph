//! A `|span|` pair read out of a Rust line is source text, not a name.
//!
//! `let loaded = rx!(r"a|b\.c d)|g");`: the closure-parameter reader takes the
//! text between the first two pipes and used to copy it into the event JSON
//! raw, so the backslash of `\.` reached the file as an invalid JSON escape and
//! every consumer of the facts failed to parse it.
//!
//! What is pinned: every backslash in an event is a JSON escape.

#![cfg(all(feature = "deep", feature = "parser"))]

#[path = "../src/facts.rs"]
mod facts;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/langs.rs"]
mod langs;
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;

#[test]
fn a_pipe_span_with_a_backslash_stays_valid_json() {
    let source = "fn f() {\n    let loaded = rx!(r\"a|b\\.c d)|g\");\n}\n";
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
                "invalid JSON escape \\\\{next} in {}: {}",
                symbol.name,
                symbol.events
            );
        }
    }
}
