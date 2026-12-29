//! Kotlin Rich Errors (`+RichErrors`): `error class` modifier and `A | B` union types.
//!
//! `error` is a soft modifier before a declaration (`class` / `object`) and remains
//! usable as an identifier, a call inside functions (`error("boom")`), and a top-level
//! script statement call (`error("ERROR DURING CONFIGURATION PHASE")`).
//! `|` forms a `union_type` in type positions, including parenthesised extension
//! receivers `(Int | Error1).extension()` and annotated union types.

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

use deep_integration::{Cst, Lang};
use facts::Facts;

fn parse_cst(source: &str) -> Cst {
    deep_integration::parse_file(source.as_bytes(), Lang::Kotlin).expect("a Kotlin tree")
}

fn has_kind(cst: &Cst, target: &str) -> bool {
    let lang = Lang::Kotlin.language();
    cst.nodes.iter().any(|n| lang.name(n.kind) == target)
}

fn call_paths(facts: &Facts) -> Vec<String> {
    let mut out = Vec::new();
    for symbol in &facts.symbols {
        for call in &symbol.calls {
            out.push(call.path.clone());
        }
    }
    out
}

const RICH_ERRORS: &str = "\
// LANGUAGE: +RichErrors

@Target(AnnotationTarget.TYPE) annotation class Ann1
@Target(AnnotationTarget.TYPE) annotation class Ann2
@Target(AnnotationTarget.TYPE) annotation class Ann3

error class Error1
error class Error2

fun foo(x: String | Error1 | Error2) {}
fun bar(x: Error1 | Error2) {}
fun baz(): String | Error1 | Error2 = TODO()
fun foobar(): Error1 | Error2 = TODO()
fun (Int | Error1).extension() {}

val annotatedType: @Ann1 (@Ann2 String | @Ann3 Error1) = TODO()
";

#[test]
fn rich_errors_parse_without_errors() {
    let cst = parse_cst(RICH_ERRORS);
    assert_eq!(cst.errors, 0, "expected 0 CST errors, got {}", cst.errors);
    assert!(has_kind(&cst, "union_type"), "expected union_type node in CST");

    let deep = deep_facts::extract(RICH_ERRORS.as_bytes(), &cst, Lang::Kotlin);
    for name in ["Error1", "Error2", "foo", "bar", "baz", "foobar", "extension"] {
        assert!(
            deep.symbols.iter().any(|s| s.name == name),
            "missing symbol {name}: {:?}",
            deep.symbols.iter().map(|s| &s.name).collect::<Vec<_>>()
        );
    }
    assert!(
        deep.symbols.iter().any(|s| s.events.contains("annotatedType")),
        "missing property event for annotatedType"
    );
}

const SOFT_KEYWORD: &str = "\
fun check(ok: Boolean) {
    val error = 1
    if (!ok) {
        error(\"boom\")
    }
    println(error)
}
";

#[test]
fn error_remains_usable_as_identifier_and_call() {
    let cst = parse_cst(SOFT_KEYWORD);
    assert_eq!(cst.errors, 0, "expected 0 CST errors for soft keyword usage, got {}", cst.errors);

    let deep = deep_facts::extract(SOFT_KEYWORD.as_bytes(), &cst, Lang::Kotlin);
    assert!(
        deep.symbols.iter().any(|s| s.name == "check"),
        "missing symbol check"
    );
    let calls = call_paths(&deep);
    assert!(
        calls.iter().any(|c| c == "error"),
        "missing call to error(): {calls:?}"
    );
}

const SCRIPT_ERROR_CALL: &str = "error(\"ERROR DURING CONFIGURATION PHASE\")\n";

#[test]
fn top_level_script_error_call_parses_and_matches_lexer() {
    let cst = parse_cst(SCRIPT_ERROR_CALL);
    assert_eq!(cst.errors, 0, "expected 0 CST errors for top-level script error(), got {}", cst.errors);

    let language = langs::by_content("kts", SCRIPT_ERROR_CALL.as_bytes()).expect("a Kotlin script row");
    let lexer = parser::parse(SCRIPT_ERROR_CALL.as_bytes(), language);
    let deep = deep_facts::extract(SCRIPT_ERROR_CALL.as_bytes(), &cst, Lang::Kotlin);

    let lex_calls = call_paths(&lexer);
    let deep_calls = call_paths(&deep);
    assert!(
        deep_calls.iter().any(|c| c == "error"),
        "missing deep call to error(): {deep_calls:?}"
    );
    assert_eq!(lex_calls, deep_calls, "lexer and deep script calls differ");
}
