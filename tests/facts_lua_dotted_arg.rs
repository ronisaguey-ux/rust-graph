//! A dotted name in a Lua argument list is one value, and so is a module that
//! is required among the arguments.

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

const PORT: &str = "local function port_of()\n  local port = tonumber(var.remote_port, 10)\n  return port\nend\nlocal ok = pcall(require \"kong.api.routes.health\")\n";

#[test]
fn lua_dotted_argument_is_one_name() {
    let bytes = PORT.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Lua).expect("deep parse");
    let record = deep_facts::extract(bytes, &cst, Lang::Lua);
    let events: String = record.symbols.iter().map(|s| s.events.as_str()).collect::<Vec<_>>().join("\n");
    assert!(
        events.contains(r#"["c",0,0,[["n","var.remote_port"],0]]"#),
        "the dotted argument is not in the record: {events}"
    );
    assert!(
        events.contains(r#"[["n","kong.api.routes.health"]]"#),
        "the module that is an argument is not in the record: {events}"
    );
}
