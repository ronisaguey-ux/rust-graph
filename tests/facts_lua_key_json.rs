//! A Lua table key that is a string in brackets leaves the record valid JSON,
//! and the functions behind it are found.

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

const ROUTES: &str = "return {\n  [\"/cache/:key\"] = {\n    GET = function(self)\n      return 1\n    end,\n  },\n}\n";

#[test]
fn lua_bracketed_string_key_stays_out_of_the_events() {
    let bytes = ROUTES.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Lua).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Lua);
    let events: String = record.symbols.iter().map(|s| s.events.as_str()).collect::<Vec<_>>().join("\n");
    assert!(!events.contains("/cache/:key"), "the text of a key reached the record: {events}");
    assert!(
        record.symbols.iter().any(|symbol| symbol.name == "GET" && symbol.line == 3 && symbol.end_line == 5),
        "the function in the table is not a symbol of its own"
    );
}
