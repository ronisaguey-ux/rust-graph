//! A Lua table key that is a string in brackets is written as JSON.
//!
//! The Lua deep reader (`augment_lua_r39`) wrote each assignment target as
//! `"{t}"` straight from the source text, so `["/cache/:key"] = {` became the
//! target `"["/cache/:key"]"`: the graph for corpus45/lua (kong
//! api/routes/cache.lua line 5) was invalid JSON under `--deep`.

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
fn lua_bracketed_string_key_target_is_escaped() {
    let bytes = ROUTES.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Lua).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Lua);
    let events: String = record.symbols.iter().map(|s| s.events.as_str()).collect::<Vec<_>>().join("\n");
    assert!(
        !events.contains("\"[\"/cache/:key\"]\""),
        "an unescaped target reached the record: {events}"
    );
    assert!(
        events.contains("\"[\\\"/cache/:key\\\"]\""),
        "the bracketed key is not written as an escaped JSON string: {events}"
    );
}
