//! An Awk call argument is the expression itself, not a wrapper.
//!
//! The grammar wrapped every argument in an `argument` node, and `form`'s
//! default arm returns the constant for a wrapper whose only child is a leaf:
//! `f(b)` wrote `c(0;[0])` against the lexer's `c(0;[n:b])` (358 of 402 loss
//! rows on corpus45/awk). The grammar now puts `_expression` in the argument
//! list directly.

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

// The crate root's `deep_integration` comes from the pipeline's gate glob,
// as in tests/guard_truth.rs, so `deep_facts` and this test share one `Lang`.
use pipeline::gate::*;

use deep_integration::Lang;

const SOURCE: &str = "function f(x, y) { return x }\nBEGIN { n = f(b, c) }\n";

#[test]
fn awk_call_arguments_keep_the_argument_expressions() {
    let bytes = SOURCE.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Awk).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Awk);
    let events: String = record.symbols.iter().map(|s| s.events.as_str()).collect::<Vec<_>>().join("\n");
    let idx = record.symbols[0]
        .calls
        .iter()
        .position(|c| c.path == "f")
        .expect("call to f recorded on module");
    let expected = format!("[\"c\",{idx},0,[[\"n\",\"b\"],[\"n\",\"c\"]]]");
    assert!(
        events.contains(&expected),
        "the call's arguments are not in the record (wanted {expected}): {events}"
    );
    assert!(
        !events.contains(&format!("[\"c\",{idx},0,[0,0]]")),
        "an argument was read as the constant: {events}"
    );
}