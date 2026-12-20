//! A member read that is not a call is still a reference.
//!
//! `const f = obj.method` and `setTimeout(this.tick, 100)` name a member
//! without calling it. Only call facts reached the resolver, so a getter or a
//! method passed as a value had no edge and the member looked unused.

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

#[allow(unused_imports)]
use pipeline::gate::*;

use deep_integration::Lang;

fn deep(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript)
}

fn call_paths(facts: &facts::Facts) -> Vec<String> {
    facts
        .symbols
        .iter()
        .flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone()))
        .collect()
}

#[test]
fn a_member_read_records_the_member() {
    let source = r#"
class Stack {
  get stackableElements() { return 1; }
  tick() {}
  run(obj) {
    const f = obj.method;
    setTimeout(this.tick, 100);
    const g = this.stackableElements;
  }
}
"#;
    let calls = call_paths(&deep(source));
    let references = |name: &str| calls.iter().any(|path| path == name || path.ends_with(&format!(".{name}")));
    assert!(references("method"), "obj.method is a reference: {calls:?}");
    assert!(references("tick"), "this.tick passed as a callback is a reference: {calls:?}");
    assert!(references("stackableElements"), "a getter read is a reference: {calls:?}");
}

#[test]
fn an_object_literal_key_is_not_a_member_read() {
    let source = "function run(obj) {\n  const o = { method: 1, other: obj.method };\n  return o;\n}\n";
    let calls = call_paths(&deep(source));
    let method_reads: Vec<&String> = calls.iter().filter(|path| path.as_str() == "method" || path.ends_with(".method")).collect();
    assert_eq!(method_reads, vec![&"obj.method".to_string()], "only the value is a reference, not the key: {calls:?}");
}
