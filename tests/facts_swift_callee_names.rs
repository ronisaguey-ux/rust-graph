//! A trailing-closure callee names a callable, including a dotted modifier.
//!
//! 'VStack { ... }' names VStack, 'items.forEach { ... }' names forEach on
//! items, and '.padding { ... }' names padding with no receiver to hang it on.
//! The last one was recorded only as '.padding', a path that resolves to
//! nothing, so every modifier used only as a trailing closure looked unused.
//! A declaration head and an attribute are still not callables.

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

fn extract(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Swift).expect("a Swift tree");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Swift)
}

/// Call paths recorded under the symbol named 'name'.
fn calls_of(source: &str, name: &str) -> Vec<String> {
    let extracted = extract(source);
    let mut out = Vec::new();
    for symbol in &extracted.symbols {
        if symbol.name == name {
            for call in &symbol.calls {
                out.push(call.path.clone());
            }
        }
    }
    out
}

#[test]
fn a_bare_type_trailing_closure_records_its_callee() {
    let source = "func run() {\n    VStack {\n        Text(title)\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "VStack"), "the type callee is missing: {calls:?}");
}

#[test]
fn a_member_trailing_closure_records_callee_and_receiver() {
    let source = "func run(items: [Int]) {\n    items.forEach { item in\n        consume(item)\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "items.forEach"), "the member callee lost its receiver: {calls:?}");
}

#[test]
fn a_dotted_modifier_trailing_closure_records_the_modifier_name() {
    let source = "func run() {\n    Text(\"x\")\n        .padding {\n            4\n        }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "padding"), "the modifier name is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == ".padding"), "the dotted modifier path is missing: {calls:?}");
}

#[test]
fn a_declaration_or_attribute_is_not_a_callable() {
    let source = "@MainActor\nstruct S {\n    func run() {\n        work()\n    }\n}\n";
    let calls = calls_of(source, "run");
    for name in ["S", "MainActor", "run", "func", "struct"] {
        assert!(!calls.iter().any(|call| call == name), "'{name}' read as a callable: {calls:?}");
    }
    assert!(calls.iter().any(|call| call == "work"), "the real call is missing: {calls:?}");
}
