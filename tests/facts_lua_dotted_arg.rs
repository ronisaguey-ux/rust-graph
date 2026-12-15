//! A dotted name in a Lua argument list is also its segments.
//!
//! The guard pairs a lexer name by prefix: it accepts "var" for "var.x" but
//! never "x" for "var.x". The one-pass lexer writes the last segment of a
//! member expression ("remote_port" for "var.remote_port"), so a deep record
//! that keeps only the full dotted path loses the argument
//! (corpus45/lua/kong router/traditional.lua line 1795).

#![cfg(all(feature = "deep", feature = "parser"))]

// The Lua campaign's floor, recorded where the next lane will look: 184 loss
// rows at the start, 41 after the first pass, 15 after the dotted-name and
// paren-free argument fix, 8 after one value per call argument. The 8 left sit
// in 7 files and are 8 distinct shapes, not one class: response.lua 341/344 (a
// call whose first argument the lexer reads as a merge), node.lua 206 (an
// argument list one constant short), manager.lua 695, connector.lua 166,
// init.lua 1132, access.lua 854, mp_rpc.lua 38 (a receiver the augment did not
// carry into its call). Each would be a heuristic of its own with a corpus
// cycle behind it, so they are left as the floor rather than chased.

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

const PORT: &str = "local function port_of()\n  local port = tonumber(var.remote_port, 10)\n  return port\nend\nlocal ok = pcall(require \"kong.api.routes.health\")\n";

#[test]
fn lua_dotted_argument_keeps_its_last_segment() {
    let bytes = PORT.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Lua).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Lua);
    let events: String = record.symbols.iter().map(|s| s.events.as_str()).collect::<Vec<_>>().join("\n");
    assert!(
        events.contains(r#"["n","remote_port"]"#),
        "the last segment of a dotted argument is not in the record: {events}"
    );
    assert!(
        events.contains(r#"["n","require"]"#),
        "the name of a parenthesis-free call argument is not in the record: {events}"
    );
}
