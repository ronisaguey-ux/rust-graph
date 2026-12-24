//! A Fortran line whose eighth byte falls inside a multi-byte character
//! does not panic the deep reader.
//!
//! The text pass it once had tested each keyword with `tr[..N]`, a str slice at a
//! fixed byte count. On corpus45/fortran (lapack SRC, a `“` in a comment
//! or string) the slice ended inside the character and the whole `--deep`
//! build aborted: "end byte index 8 is not a char boundary".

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

const SRC: &str = "      PROGRAM P\n      abcdefg\u{201c}quoted\u{201d}\n      END PROGRAM P\n";

#[test]
fn fortran_keyword_probe_on_multibyte_line_does_not_panic() {
    let bytes = SRC.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Fortran).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Fortran);
    assert!(!record.symbols.is_empty(), "the program symbol is missing");
}
