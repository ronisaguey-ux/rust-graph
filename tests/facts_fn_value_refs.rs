//! A function named as a value references the function.
//!
//! `emitter.on('x', handler)`, `map(fn)`, `sorted(xs, key=get_key)`,
//! `{"a": handle}`, `[f, g]`, `const h = handler` and `$(func)` all name a
//! function without calling it. Only call facts reached the resolver, so a
//! callback, a listener or a function stored in a table had no edge and looked
//! unused.
//!
//! A name bound as a parameter or a local shadows the function of the same
//! name: the local wins and no reference is recorded. A string `'handler'` is
//! not a reference, and `obj.method` without parens is a member reference, not
//! a call to a bare `method`.
//!
//! Run with `cargo test --features "deep parser" --test facts_fn_value_refs`.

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

fn deep(source: &str, lang: Lang) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), lang).expect("a tree");
    deep_facts::extract(source.as_bytes(), &cst, lang)
}

fn owner_calls(facts: &facts::Facts, name: &str) -> Vec<String> {
    facts
        .symbols
        .iter()
        .filter(|symbol| symbol.name == name)
        .flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone()))
        .collect()
}

fn module_calls(facts: &facts::Facts) -> Vec<String> {
    facts.symbols[0].calls.iter().map(|call| call.path.clone()).collect()
}

fn references(calls: &[String], name: &str) -> bool {
    calls.iter().any(|path| path == name || path.ends_with(&format!(".{name}")))
}

#[test]
fn python_arguments_containers_and_assignments_reference_functions() {
    let source = r#"
def handler():
    pass

def get_key(item):
    return item

def run(items):
    register(handler)
    sorted(items, key=get_key)
    table = {"a": handler}
    funcs = [handler, get_key]
    callback = handler
"#;
    let calls = owner_calls(&deep(source, Lang::Python), "run");
    assert!(references(&calls, "handler"), "register(handler) names handler: {calls:?}");
    assert!(references(&calls, "get_key"), "key=get_key names get_key: {calls:?}");
    assert!(calls.iter().filter(|path| path.as_str() == "handler").count() >= 3, "each value position names handler: {calls:?}");
}

#[test]
fn javascript_arguments_containers_and_assignments_reference_functions() {
    let source = r#"
function handler() {}
function getKey() {}
function run(emitter, items) {
  emitter.on('x', handler);
  items.map(handler);
  const table = { a: handler };
  const funcs = [handler, getKey];
  const callback = handler;
}
"#;
    let calls = owner_calls(&deep(source, Lang::JavaScript), "run");
    assert!(references(&calls, "handler"), "emitter.on('x', handler) names handler: {calls:?}");
    assert!(references(&calls, "getKey"), "[handler, getKey] names getKey: {calls:?}");
}

#[test]
fn rust_arguments_containers_and_assignments_reference_functions() {
    let source = r#"
fn handler() {}
fn get_key(_x: i32) -> i32 { 0 }
fn run() {
    register(handler);
    let table = [handler];
    let callback = handler;
    lookup(handler, get_key);
}
"#;
    let calls = owner_calls(&deep(source, Lang::Rust), "run");
    assert!(references(&calls, "handler"), "register(handler) names handler: {calls:?}");
    assert!(references(&calls, "get_key"), "lookup(handler, get_key) names get_key: {calls:?}");
}

#[test]
fn a_substitution_names_the_function_it_runs() {
    let source = "func() { echo hi; }
x=$(func)
";
    let facts = deep(source, Lang::Shell);
    let calls: Vec<String> = facts.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone())).collect();
    assert!(references(&calls, "func"), "$(func) runs func: {calls:?}");
}

#[test]
fn a_local_shadows_the_function_of_the_same_name() {
    let python = r#"
def handler():
    pass

def run():
    handler = 1
    register(handler)
"#;
    let calls = owner_calls(&deep(python, Lang::Python), "run");
    assert!(!references(&calls, "handler"), "the local handler wins: {calls:?}");

    let javascript = r#"
function handler() {}
function run(handler) {
  register(handler);
}
"#;
    let calls = owner_calls(&deep(javascript, Lang::JavaScript), "run");
    assert!(!references(&calls, "handler"), "the parameter handler wins: {calls:?}");

    let rust = r#"
fn handler() {}
fn run(handler: fn()) {
    register(handler);
}
"#;
    let calls = owner_calls(&deep(rust, Lang::Rust), "run");
    assert!(!references(&calls, "handler"), "the parameter handler wins: {calls:?}");
}

#[test]
fn a_string_and_a_member_are_not_bare_references() {
    let source = r#"
function handler() {}
function run(obj) {
  register('handler');
  const f = obj.method;
}
"#;
    let calls = owner_calls(&deep(source, Lang::JavaScript), "run");
    assert!(!references(&calls, "handler"), "a string is not a reference: {calls:?}");
    assert!(calls.iter().any(|path| path == "obj.method"), "a member read keeps its receiver: {calls:?}");
    assert!(!calls.iter().any(|path| path == "method"), "a member read is not a bare call: {calls:?}");
}
