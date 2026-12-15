//! Go: the receiver is spelled `self`, and only the receiver is.
//!
//! The one-pass lexer renames a method's receiver to `self` for the length of
//! its body, so `in.Stack.Next()` is the call `self.Stack.Next` and a local
//! variable of the same name is left alone. The CST reader builds the same path
//! from the frame's receiver, so the two records must agree for every mix of a
//! receiver and a local that shares a segment name with it.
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
use facts::Facts;

fn lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("go", source.as_bytes()).expect("a Go row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Go).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Go)
}

/// One row per shape the receiver takes. Each source is the smallest file that
/// writes the shape, and `in`/`as` are ordinary identifiers in Go.
const COVERAGE: &[(&str, &str)] = &[
    (
        "a call through a field of the receiver",
        "package p\n\ntype stack struct{}\n\nfunc (s *stack) pop() int { return 0 }\n\ntype input struct {\n\tstack stack\n}\n\nfunc (in *input) next() int {\n\ttok := in.stack.pop()\n\treturn tok\n}\n",
    ),
    (
        "a call through a field of a local named as",
        "package p\n\ntype reader struct {\n\tinner *reader\n}\n\nfunc (r *reader) peek() int { return 0 }\n\nfunc (in *reader) scan(as *reader) int {\n\tgot := as.inner.peek()\n\treturn got\n}\n",
    ),
    (
        "a call through a field of a local named in",
        "package p\n\ntype stack struct{}\n\nfunc (s *stack) pop() int { return 0 }\n\ntype input struct {\n\tstack stack\n}\n\nfunc run(in *input) int {\n\ttok := in.stack.pop()\n\treturn tok\n}\n",
    ),
    (
        "a call through a field of a receiver named as",
        "package p\n\ntype reader struct {\n\tinner *reader\n}\n\nfunc (r *reader) peek() int { return 0 }\n\nfunc (as *reader) scan() int {\n\tgot := as.inner.peek()\n\treturn got\n}\n",
    ),
];

/// Shapes that still disagree.
const KNOWN_GAPS: &[(&str, &str, &str)] = &[];

#[test]
fn every_go_receiver_shape_writes_the_same_record() {
    let mut failed: Vec<String> = Vec::new();
    for (name, source) in COVERAGE {
        let lexer = lexer_facts(source);
        let deep = deep_facts(source);
        let verdict = pipeline::loses(&lexer, &deep);
        if verdict.lost() {
            failed.push(format!("{name}: {verdict:?}"));
        }
    }
    assert!(failed.is_empty(), "Go receiver paths disagree with the lexer:\n{}", failed.join("\n"));
}

#[test]
fn the_known_go_receiver_gaps_are_still_gaps() {
    for (name, source, disagreement) in KNOWN_GAPS {
        let verdict = pipeline::loses(&lexer_facts(source), &deep_facts(source));
        assert!(verdict.lost(), "{name} now reads cleanly — move it into COVERAGE: {disagreement}");
    }
}
