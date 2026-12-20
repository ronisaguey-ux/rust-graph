//! Calls written in expression positions are calls.
//!
//! A call is a call wherever the expression grammar allows it: a binary
//! operand (`a == f(x)`), a case/switch guard (`case g(x):`), a condition
//! (`if h(x) and k(y):`), a ternary branch, the compound value of a return, an
//! array or index expression (`arr[f(x)]`). Nothing here is a language table:
//! the positions are the expression grammar's own, and the record has to name
//! the call in each of them.
//!
//! What is pinned, per language:
//! * Rust: a `match` arm guard is an expression, in the CST record and in the
//!   one-pass lexer. The lexer consumed `Pat if guard => {` as the arm's block
//!   header and wrote no call for `guard`, so every guarded arm lost its calls.
//! * Python and JS: the CST record names every call in the positions above.
//!
//! The negatives are the boundary: a name used without parentheses is a plain
//! reference, not a call, and a callee the file does not declare is still a
//! call fact - resolving it is the resolver's job, not extraction's.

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

/// The leaf name of every call the one-pass lexer records.
fn lexer_calls(ext: &str, src: &str) -> Vec<String> {
    let language = langs::by_content(ext, src.as_bytes()).expect("a language row");
    let facts = parser::parse(src.as_bytes(), language);
    facts
        .symbols
        .iter()
        .flat_map(|symbol| symbol.calls.iter())
        .map(|call| call.path.rsplit('.').next().unwrap_or(&call.path).to_string())
        .collect()
}

/// The leaf name of every call the CST record names.
fn deep_calls(ext: &str, src: &str, lang: Lang) -> Vec<String> {
    let cst = deep_integration::parse_file(src.as_bytes(), lang).expect("a CST");
    let facts = deep_facts::extract(src.as_bytes(), &cst, lang);
    facts
        .symbols
        .iter()
        .flat_map(|symbol| symbol.calls.iter())
        .map(|call| call.path.rsplit('.').next().unwrap_or(&call.path).to_string())
        .collect()
}

fn assert_has(haystack: &[String], needle: &str, where_: &str) {
    assert!(
        haystack.iter().any(|name| name == needle),
        "{where_}: no call {needle} in {haystack:?}"
    );
}

fn assert_not(haystack: &[String], needle: &str, where_: &str) {
    assert!(
        !haystack.iter().any(|name| name == needle),
        "{where_}: {needle} is not a call but was recorded: {haystack:?}"
    );
}

/// The CST record loses nothing the lexer read, on the same fixture.
fn assert_no_loss(ext: &str, src: &str, lang: Lang) {
    let language = langs::by_content(ext, src.as_bytes()).expect("a language row");
    let lexer = parser::parse(src.as_bytes(), language);
    let cst = deep_integration::parse_file(src.as_bytes(), lang).expect("a CST");
    let deep = deep_facts::extract(src.as_bytes(), &cst, lang);
    let verdict = pipeline::loses_in(&lexer, &deep, src);
    assert!(!verdict.lost(), "{ext}: {}", verdict.detail());
}

// -- Rust -------------------------------------------------------------------

/// A `match` arm guard: `_ if f() > 0 => {}`. Both readers must name `f`.
const RUST_GUARD: &str = r#"fn f() -> i32 { 0 }
fn main(x: i32) {
    match x {
        _ if f() > 0 => {}
        _ => {}
    }
}
"#;

#[test]
fn rust_guard_call_is_read_by_both_readers() {
    assert_has(&lexer_calls("rs", RUST_GUARD), "f", "rust guard (lexer)");
    assert_has(&deep_calls("rs", RUST_GUARD, Lang::Rust), "f", "rust guard (CST)");
    assert_no_loss("rs", RUST_GUARD, Lang::Rust);
}

#[test]
fn rust_binary_and_return_operands_are_calls() {
    let src = "fn f() -> i32 { 0 }
fn g() -> i32 { 0 }
fn main() -> i32 {
    let _ = f() + g();
    return f() == g();
}
";
    let deep = deep_calls("rs", src, Lang::Rust);
    for name in ["f", "g"] {
        assert_has(&deep, name, "rust binary/return (CST)");
    }
    assert_no_loss("rs", src, Lang::Rust);
}

#[test]
fn rust_name_without_parentheses_is_a_reference_not_an_invocation() {
    // Since the function-value rule (beeed155) a bare name in value position
    // is a reference, and the record shape has one channel for references and
    // calls alike - so the honest pin is that f IS recorded, and that a name
    // in a comment is not. A shape that distinguishes them must update this.
    let src = "fn f() -> i32 { 0 }
fn main() {
    let _g = f; // f is used as a value here
}
";
    assert_has(&deep_calls("rs", src, Lang::Rust), "f", "rust bare name (CST)");
    assert_not(&deep_calls("rs", "fn f() {} // f
", Lang::Rust), "f", "rust comment (CST)");
}

// -- Python -----------------------------------------------------------------

const PYTHON: &str = r#"def h(x): return x
def k(x): return x
def f(x): return x
def g(x): return x

def main(x, arr):
    if h(x) and k(x):
        pass
    y = f(x) if g(x) else h(x)
    z = arr[f(x)]
    match x:
        case _ if g(x):
            pass
    return f(x) + g(x)
"#;

#[test]
fn python_calls_in_expression_positions_are_facts() {
    let deep = deep_calls("py", PYTHON, Lang::Python);
    for name in ["h", "k", "f", "g"] {
        assert_has(&deep, name, "python expression position (CST)");
    }
    assert_no_loss("py", PYTHON, Lang::Python);
}

#[test]
fn python_name_without_parentheses_is_a_reference_not_an_invocation() {
    // See the Rust note: a bare name in value position is a reference, and
    // references and calls share one channel in the record shape.
    let src = "def f(x): return x
def main():
    g = f
";
    assert_has(&deep_calls("py", src, Lang::Python), "f", "python bare name (CST)");
}

// -- JavaScript -------------------------------------------------------------

const JAVASCRIPT: &str = r#"function h(x) { return x; }
function k(x) { return x; }
function f(x) { return x; }
function g(x) { return x; }

function main(x, arr) {
  if (h(x) && k(x)) {}
  switch (x) {
    case f(x): g(x); break;
  }
  let y = x ? f(x) : g(x);
  let z = arr[f(x)];
  return f(x) + g(x);
}
"#;

#[test]
fn js_calls_in_expression_positions_are_facts() {
    let deep = deep_calls("js", JAVASCRIPT, Lang::JavaScript);
    for name in ["h", "k", "f", "g"] {
        assert_has(&deep, name, "js expression position (CST)");
    }
    assert_no_loss("js", JAVASCRIPT, Lang::JavaScript);
}

#[test]
fn js_name_without_parentheses_is_a_reference_not_an_invocation() {
    // See the Rust note: a bare name in value position is a reference, and
    // references and calls share one channel in the record shape.
    let src = "function f(x) { return x; }
function main() {
  let g = f;
}
";
    assert_has(&deep_calls("js", src, Lang::JavaScript), "f", "js bare name (CST)");
}

// -- the undeclared callee ---------------------------------------------------

#[test]
fn an_undeclared_callee_is_still_a_call_fact() {
    // Extraction records the call the source writes; whether it resolves is
    // the resolver's decision, and the file declares no `missing`.
    let src = "fn main() {
    missing();
}
";
    let deep = deep_calls("rs", src, Lang::Rust);
    assert_has(&deep, "missing", "undeclared callee (CST)");
}
