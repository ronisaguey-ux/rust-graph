//! A Solidity call argument that is a binary expression keeps its operands.
//!
//! The grammar names its binary nodes after the precedence rule that built
//! them (`comparison`, `arithmetic`, ...), and `form` had no arm for those
//! kinds: `require(a == b)` came back as the constant argument `c(0;[0])`
//! against the lexer's `c(0;[m:[n:a,n:b]])` (62 fallback files, 9437 LOC in
//! DifferentialNameValue on corpus45/solidity).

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

const SOURCE: &str = "contract T {\n    function f(uint a, uint b) public {\n        require(a == b);\n        require(a + b > 0);\n    }\n}\n";

#[test]
fn solidity_binary_call_arguments_keep_their_operands() {
    let bytes = SOURCE.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Solidity).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Solidity);
    let events: String = record.symbols.iter().map(|s| s.events.as_str()).collect::<Vec<_>>().join("\n");
    assert!(
        events.contains("[\"m\",[[\"n\",\"a\"],[\"n\",\"b\"]]]"),
        "the comparison's operands are not in the call's value: {events}"
    );
    assert!(
        events.contains("[\"x\",4,[\"c\",1,0,[[\"m\",[[\"n\",\"a\"],[\"n\",\"b\"]]]]]]"),
        "the arithmetic operand of the comparison is not in the call's value: {events}"
    );
}