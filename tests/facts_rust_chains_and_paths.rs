//! General Rust CST fact-reader regressions:
//! 1. Deep method-call builder chains (> 64 chained calls) keep the root call
//!    and every chained call without truncating at `MAX_READ_DEPTH`.
//! 2. `use` paths with whitespace, newlines, or comments around `::` normalize
//!    to the same dot-separated module and alias as the one-pass reader.
//! 3. Indexed callables inside macro token trees (`name[a][b](c)`) record the
//!    call at the `(` line.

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

fn extract_both(source: &str) -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
    (lexer, deep)
}

#[test]
fn rust_long_builder_chain_keeps_root_call() {
    let mut source = String::from("pub fn build() -> Builder {\n    Builder::new()\n");
    for i in 0..80 {
        source.push_str(&format!("        .step(\"s{i}\")\n"));
    }
    source.push_str("}\n");

    let (lexer, deep) = extract_both(&source);
    let verdict = pipeline::loses_in(&lexer, &deep, &source);
    assert!(!verdict.lost(), "long chain lost facts: {}", verdict.detail());
    let calls: Vec<&facts::Call> = deep.symbols.iter().flat_map(|s| s.calls.iter()).collect();
    assert!(
        calls.iter().any(|c| c.path == "Builder.new" && c.line == 2),
        "expected Builder.new at line 2, got: {:?}",
        calls.iter().take(5).collect::<Vec<_>>()
    );
    let step_calls = calls.iter().filter(|c| c.path == ".step").count();
    assert_eq!(step_calls, 80, "expected all 80 chained .step calls");
}

#[test]
fn rust_use_path_whitespace_and_comments_normalize() {
    let source = concat!(
        "use lsp_types:: Position;\n",
        "use std::\n    io::Write;\n",
        "use core::/* mid */fmt::Display;\n",
        "fn use_all() { let _ = (Position, Write, Display); }\n",
    );
    let (lexer, deep) = extract_both(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "use path whitespace lost facts: {}", verdict.detail());
    for (module, alias) in [
        ("lsp_types.Position", "Position"),
        ("std.io.Write", "Write"),
        ("core.fmt.Display", "Display"),
    ] {
        assert!(
            deep.imports.iter().any(|imp| imp.module == module && imp.alias == alias),
            "missing import {module} as {alias} in {:?}",
            deep.imports
        );
    }
}

#[test]
fn rust_macro_token_tree_indexed_callable() {
    let source = concat!(
        "rules! {\n",
        "    prop: property_head [\":\" _type] [type_constraints]\n",
        "        ([\"by\" _expr | \"=\" _expr])?,\n",
        "}\n",
    );
    let (lexer, deep) = extract_both(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "indexed macro callable lost facts: {}", verdict.detail());
    let calls: Vec<&facts::Call> = deep.symbols.iter().flat_map(|s| s.calls.iter()).collect();
    assert!(
        calls.iter().any(|c| c.path == "property_head" && c.line == 3),
        "expected property_head call at line 3, got: {:?}",
        calls
    );
}
