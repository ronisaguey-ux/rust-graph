//! A Crystal `def` return type is no symbol of the file.
//!
//! The one-pass reader used to file the word after the return-type colon as a
//! function, so `def backtrace : Array(String)` defined an `Array`. The method
//! is the only thing such a line defines, for both readers.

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
fn crystal_def_return_type_is_no_symbol() {
    let bytes = SOURCE.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Crystal).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Crystal);
    let named: Vec<(&str, u32)> = record.symbols.iter().skip(1).map(|symbol| (symbol.name.as_str(), symbol.line)).collect();
    assert_eq!(named, [("backtrace", 1), ("new", 5)]);
}
