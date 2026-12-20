//! A trailing closure is part of its call site, and a declaration is not a call.
//!
//! Coroner over a Swift corpus (VirtualBuddy) reported hundreds of symbols as
//! never called. Two general shapes fed it: a call whose only argument is a
//! trailing closure (`VStack { … }`) recorded no callee call, so a type used
//! only that way looked unused; and the line reader took a declaration's own
//! name (`func f(`) or a type-position keyword (`some View`) as a call, marking
//! symbols used by their declaration or by an attribute alone.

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

/// Every call path recorded anywhere in the file's symbols.
fn calls(source: &str) -> Vec<String> {
    let extracted = extract(source);
    let mut out = Vec::new();
    for symbol in &extracted.symbols {
        for call in &symbol.calls {
            out.push(call.path.clone());
        }
    }
    out
}

/// Call paths recorded under the symbol named `name`.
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
fn a_swift_opaque_type_keyword_is_not_a_call() {
    let source = "func f() -> some View {\n    body()\n}\nfunc g(x: some Foo) {\n    use(x)\n}\n";
    let calls = calls(source);
    assert!(!calls.iter().any(|call| call == "some"), "`some` read as a callable: {calls:?}");
    assert!(calls.iter().any(|call| call == "body"), "the real call is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "use"), "the real call is missing: {calls:?}");
}

#[test]
fn a_swift_attribute_is_not_a_call() {
    let source = "@MainActor\nstruct S {\n    @available(iOS 15, *)\n    @State private var x = 0\n    @objc func f() {\n        body()\n    }\n}\n";
    let calls = calls(source);
    for attribute in ["MainActor", "available", "State", "objc"] {
        assert!(!calls.iter().any(|call| call == attribute), "`{attribute}` read as a callable: {calls:?}");
    }
    assert!(calls.iter().any(|call| call == "body"), "the real call is missing: {calls:?}");
}

#[test]
fn a_swift_declaration_head_is_not_a_call() {
    let source = "protocol P {\n    func g()\n}\nstruct S {\n    func run() {\n        work()\n    }\n}\n";
    let calls = calls(source);
    assert!(!calls.iter().any(|call| call == "g"), "the protocol requirement read as a call: {calls:?}");
    assert!(!calls.iter().any(|call| call == "run"), "the function declaration read as a call: {calls:?}");
    assert!(calls.iter().any(|call| call == "work"), "the real call is missing: {calls:?}");
}

#[test]
fn a_trailing_closure_call_records_its_callee() {
    let source = "func run() {\n    VStack {\n        Text(title)\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "VStack"), "the trailing-closure callee is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "Text"), "the closure body's call is missing: {calls:?}");
}

#[test]
fn a_trailing_closure_body_belongs_to_the_enclosing_callable() {
    let source = "func run() {\n    DispatchQueue.main.async {\n        work()\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "DispatchQueue.main.async"), "the callee is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "work"), "the closure body's call is not under `run`: {calls:?}");
}

#[test]
fn a_parenthesized_trailing_closure_keeps_its_body_calls() {
    let source = "func run() {\n    Window(Text(title), id: 1) {\n        LibraryView()\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "Window"), "the callee is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "LibraryView"), "the closure body's call is missing: {calls:?}");
}

#[test]
fn the_guard_agrees_on_trailing_closures_and_attributes() {
    for source in [
        "func run() {\n    VStack {\n        Text(title)\n    }\n}\n",
        "func run() {\n    Window(Text(title), id: 1) {\n        LibraryView()\n    }\n}\n",
        "@MainActor\nstruct S {\n    @available(iOS 15, *)\n    func f() {\n        body()\n    }\n}\n",
        "func f() -> some View {\n    body()\n}\n",
    ] {
        let language = langs::by_content("swift", source.as_bytes()).expect("a Swift row");
        let lexer = parser::parse(source.as_bytes(), language);
        let deep = extract(source);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}

#[test]
fn a_member_call_with_a_trailing_closure_keeps_its_receiver() {
    let source = "func run(items: [Int]) {\n    items.forEach { item in\n        consume(item)\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(
        calls.iter().any(|call| call == "items.forEach"),
        "the member callee lost its receiver: {calls:?}"
    );
    assert!(calls.iter().any(|call| call == "consume"), "the closure body's call is missing: {calls:?}");
}

#[test]
fn a_plain_call_with_a_trailing_closure_keeps_both_names() {
    let source = "func run() {\n    VStack {\n        Text(\"x\")\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "VStack"), "the trailing-closure callee is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "Text"), "the closure body's call is missing: {calls:?}");
}

#[test]
fn a_call_with_parenthesised_and_trailing_arguments_keeps_both() {
    let source = "func run() {\n    Window(Text(title), id: 1) {\n        LibraryView()\n    }\n}\n";
    let calls = calls_of(source, "run");
    assert!(calls.iter().any(|call| call == "Window"), "the callee is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "Text"), "the parenthesised argument's call is missing: {calls:?}");
    assert!(calls.iter().any(|call| call == "LibraryView"), "the trailing closure body's call is missing: {calls:?}");
}
