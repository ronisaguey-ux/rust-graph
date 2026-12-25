//! Identifiers in Rust macro token trees reference declared items.
//!
//! `criterion_group!(benches, bench_a, bench_b)` and `criterion_main!(benches)`
//! list functions by name; `#[case(fixture)]` names a fixture; `quote! { #item }`
//! interpolates an item. None of them is a call expression, so only the macro's
//! own name reached the record and every listed item looked unused.
//!
//! Full macro expansion is out of scope: a bare token is read as a name and the
//! resolver decides whether a declaration of that name exists. A field
//! (`struct S { f: i32 }`), a named argument and a local binding are not
//! references, and a string's content is never one.
//!
//! Run with `cargo test --features "deep parser" --test facts_rust_macro_refs`.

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
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;
use facts::Facts;

fn extract(src: &str) -> Facts {
    let bytes = src.as_bytes();
    let cst = deep_integration::parse_file(bytes, Lang::Rust).expect("a Rust tree");
    deep_facts::extract(bytes, &cst, Lang::Rust)
}

fn module_calls(facts: &Facts) -> Vec<String> {
    facts.symbols[0].calls.iter().map(|call| call.path.clone()).collect()
}

fn owner_calls(facts: &Facts, owner: &str) -> Vec<String> {
    facts
        .symbols
        .iter()
        .filter(|symbol| symbol.name == owner)
        .flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone()))
        .collect()
}

fn references(calls: &[String], name: &str) -> bool {
    calls.iter().any(|path| path == name || path.ends_with(&format!(".{name}")))
}

#[test]
fn criterion_group_and_main_list_functions() {
    let source = r#"
fn bench_a() {}
fn bench_b() {}
criterion_group!(benches, bench_a, bench_b);
criterion_main!(benches);
"#;
    let calls = module_calls(&extract(source));
    assert!(references(&calls, "bench_a"), "criterion_group lists bench_a: {calls:?}");
    assert!(references(&calls, "bench_b"), "criterion_group lists bench_b: {calls:?}");
    assert!(references(&calls, "benches"), "criterion_main names benches: {calls:?}");
}

#[test]
fn case_attribute_names_fixtures() {
    let source = r#"
fn fixture_user() {}
fn fixture_db() {}
#[case(fixture_user)]
fn one() {}
#[case::db(fixture_db, 2)]
fn two() {}
"#;
    let calls = module_calls(&extract(source));
    assert!(references(&calls, "fixture_user"), "#[case(fixture_user)] names it: {calls:?}");
    assert!(references(&calls, "fixture_db"), "#[case::db(fixture_db, 2)] names it: {calls:?}");
}

#[test]
fn quote_interpolation_names_the_item() {
    let source = r#"
fn interpolated() {}
fn build() {
    let tokens = quote! { #interpolated };
    tokens
}
"#;
    let calls = owner_calls(&extract(source), "build");
    assert!(references(&calls, "interpolated"), "quote! interpolates interpolated: {calls:?}");
}

#[test]
fn string_content_is_not_a_reference() {
    let source = r#"
fn handler() {}
fn log() {
    println!("handler is only text");
}
"#;
    let calls = owner_calls(&extract(source), "log");
    assert!(!references(&calls, "handler"), "a string is not a reference: {calls:?}");
}

#[test]
fn a_plain_expression_argument_keeps_its_call() {
    let source = r#"
fn handler() {}
fn run() {
    println!("{}", handler());
}
"#;
    let calls = owner_calls(&extract(source), "run");
    assert!(references(&calls, "handler"), "handler() is still a call: {calls:?}");
}

#[test]
fn a_local_in_a_macro_is_not_the_function() {
    let source = r#"
fn handler() {}
fn run() {
    let handler = 1;
    register!(handler);
}
"#;
    let calls = owner_calls(&extract(source), "run");
    assert!(!references(&calls, "handler"), "the local handler wins: {calls:?}");
}

#[test]
fn a_field_in_a_macro_struct_is_not_a_reference() {
    let source = r#"
macro_rules! make {
    () => { struct S { f: i32 } }
}
fn f() {}
"#;
    let facts = extract(source);
    let calls: Vec<String> = facts.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone())).collect();
    assert!(!references(&calls, "f"), "a struct field f is not the function f: {calls:?}");
}

#[test]
fn an_undeclared_macro_name_stays_a_name() {
    let source = "criterion_group!(benches, missing_bench);
";
    let facts = extract(source);
    let calls = module_calls(&facts);
    assert!(references(&calls, "missing_bench"), "the token is kept as a name: {calls:?}");
    assert!(
        facts.symbols.iter().all(|symbol| symbol.name != "missing_bench"),
        "nothing declares missing_bench, so there is nothing to resolve to"
    );
}
