//! A Crystal `def` return type is a symbol of kind 1, at paren depth 0.
//!
//! The one-pass reader files the word after the return-type colon as a
//! function symbol; the reader only mirrored it for `def self.` lines, so
//! `def backtrace : Array(String)` lost `Array` (and every other plain method's
//! return type). The colon inside the parameter list is not the return type:
//! `def self.new(name : String = "") : Path` declares `Path`, not `String`.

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

const SOURCE: &str = "def backtrace : Array(String)\n  self.backtrace?.not_nil!\nend\n\ndef self.new(name : String = \"\") : Path\n  new(name)\nend\n";

#[test]
fn crystal_def_return_type_is_a_symbol_at_depth_zero() {
    let bytes = SOURCE.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Crystal).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Crystal);
    let has = |name: &str, line: u32| {
        record
            .symbols
            .iter()
            .any(|symbol| symbol.name == name && symbol.kind == 1 && symbol.line == line)
    };
    assert!(has("Array", 1), "the return type of a plain def is not a symbol: {:?}", record.symbols);
    assert!(has("Path", 5), "the return type after a parameter list is not a symbol: {:?}", record.symbols);
}