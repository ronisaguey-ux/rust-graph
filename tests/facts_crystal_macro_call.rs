//! A Crystal macro expression's `skip_file` is a call to the one-pass reader.
//!
//! The grammar does not model macro expressions (`{% ... %}` is an ERROR), but
//! the lexer reads `skip_file` there as a call; without it every llvm enum
//! table opened with this line lost one call (17 files on corpus45/crystal).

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

const SOURCE: &str = "{% skip_file unless LibLLVM::VERSION_MAJOR == 10 %}\nenum AttributeKind\n  Alignment = 1\nend\n";

#[test]
fn crystal_macro_skip_file_is_recorded_as_a_call() {
    let bytes = SOURCE.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Crystal).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Crystal);
    let calls: Vec<(String, u32)> = record
        .symbols
        .iter()
        .flat_map(|symbol| symbol.calls.iter().map(|call| (call.path.clone(), call.line)))
        .collect();
    assert!(
        calls.iter().any(|(path, line)| path == "skip_file" && *line == 1),
        "the macro's skip_file call is not in the record: {calls:?}"
    );
}