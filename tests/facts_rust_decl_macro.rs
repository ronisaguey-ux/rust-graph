//! `macro name { (…) => {…}, }` (unstable `decl_macro`) is a macro definition,
//! and its body is rules, not statements.
//!
//! library/core/src/marker.rs and sync/atomic.rs: the one-pass reader took
//! `macro marker_impls` for an expression statement and every transcriber line
//! (`marker_impls! { $Trait for … }`) for a call, so the file fell back. The
//! body is read as `macro_rules!`'s is, and the header writes no value.
//!
//! What is pinned: the guard keeps all three spellings (bare, `pub`,
//! `pub(crate)`), and the lexer writes no event inside the rules.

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

const BODY: &str = " {\n    ( $Trait:ident for $T:ty $(, $($rest:tt)*)? ) => {\n        impl $Trait for $T {}\n        marker_impls! { $Trait for $($($rest)*)? }\n    },\n    ( $Trait:ident for ) => {},\n}\n\nfn f() {\n    g(1);\n}\n";

#[test]
fn rust_decl_macro_body_is_rules() {
    for head in ["macro marker_impls", "pub macro marker_impls", "pub(crate) macro marker_impls"] {
        let source = format!("{head}{BODY}");
        let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{head}: {}", verdict.detail());
        for symbol in &lexer.symbols {
            assert!(!symbol.events.contains("marker_impls"), "{head}: the lexer read the rules as code: {}", symbol.events);
        }
    }
}
