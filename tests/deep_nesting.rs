//! Adversarial nesting: every reader that recurses over nested input is
//! bounded, so a pathological file is cut, never fatal.
//!
//! Each shape segfaulted the 8 MB main-thread stack before its bound:
//! a 2,000-deep subscript chain in `path_of`, a 2,000-deep Go composite
//! literal in `decl_value`, and 2,000 nested string interpolations in the
//! one-pass lexer's `scan_interpolated -> balanced_expr -> next -> string`
//! cycle.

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

use pipeline::gate::*;

use deep_integration::Lang;

/// The harness gives a test 2 MB; the product's main thread has 8. Run the
/// case on the product's stack so the test measures the bound, not the
/// harness.
fn on_main_stack(case: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(case)
        .expect("a thread")
        .join()
        .expect("the readers must not overflow the stack");
}

/// Read the file both ways: the one-pass lexer (where the string scanner
/// recurses) and the CST plus its facts (where the value readers recurse).
fn read(suffix: &str, src: &[u8], lang: Lang) {
    if let Some(language) = langs::by_content(suffix, src) {
        let _ = parser::parse(src, language);
    }
    let cst = deep_integration::parse_file(src, lang).expect("a tree");
    let record = deep_facts::extract(src, &cst, lang);
    assert!(!record.symbols.is_empty());
}

#[test]
fn a_deep_subscript_chain_is_bounded() {
    on_main_stack(|| {
        let src = format!("int x = a{};", "[0]".repeat(2000));
        read("c", src.as_bytes(), Lang::C);
    });
}

#[test]
fn a_deep_composite_literal_is_bounded() {
    on_main_stack(|| {
        let src = format!("package p\nvar x = {}1{}", "[]int{".repeat(2000), "}".repeat(2000));
        read("go", src.as_bytes(), Lang::Go);
    });
}

#[test]
fn a_deep_interpolation_is_bounded() {
    on_main_stack(|| {
        let js = format!("let x = {}1{};", "`${".repeat(2000), "}`".repeat(2000));
        read("js", js.as_bytes(), Lang::JavaScript);
        let rb = format!("$x = {}1{}", "\"#{".repeat(2000), "}\"".repeat(2000));
        read("rb", rb.as_bytes(), Lang::Ruby);
    });
}
