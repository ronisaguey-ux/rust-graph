//! The R deep reader must not treat the continuation lines of one statement
//! as statements of their own. A data file of N numbers inside one `c(`
//! used to get a look-ahead event per line, each holding the rest of the
//! call, so the record grew with N squared (1,000 lines: 9.1 MB of events;
//! datasets/data/treering.R, 7,983 lines: 274 MB and 23 s).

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

fn data_file(n: usize) -> String {
    let mut src = String::from("\"x\" <- stats::ts(c(\n");
    for i in 0..n {
        src.push_str(&format!("{}.{:03},\n", i / 1000, i % 1000));
    }
    src.push_str("0), start = 1)\n");
    src
}

#[test]
fn r_continuation_lines_do_not_each_carry_the_rest_of_the_call() {
    let src = data_file(1000);
    let bytes = src.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::R).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::R);
    let events: usize = record.symbols.iter().map(|s| s.events.len()).sum();
    assert!(events < 1_000_000, "R deep events for a 1,000-line data file: {events} bytes");

    let language = langs::by_content("r", bytes).expect("R row");
    let lex = parser::parse(bytes, language);
    let verdict = pipeline::loses_in(&lex, &record, &src);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
