//! A grouped `use` inside a macro's token tree writes one import per item.
//!
//! ripgrep's tests/feature.rs: `rgtest!(…, |dir, cmd| { use std::{thread::sleep,
//! time::Duration}; … })`. The CST reads a macro body as a token tree, and
//! its `use` arm only knew a single path, so it stopped at the brace and wrote
//! no import while the one-pass reader wrote both.
//!
//! What is pinned is that the CST writes each item as the lexer does:
//! module `std.thread`, name `sleep`.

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

const SRC: &str = "rgtest!(f1, |dir: Dir| {\n    use std::{thread::sleep, time::Duration};\n    sleep(Duration::from_millis(200));\n});\n";

#[test]
fn rust_grouped_use_in_a_macro_writes_each_import() {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let cst = deep_integration::parse_file(SRC.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SRC.as_bytes(), &cst, Lang::Rust);
    for import in &lexer.imports {
        assert!(
            deep.imports.iter().any(|row| row.module == import.module && row.name == import.name && row.alias == import.alias),
            "the cst lost import {}.{}: {:?}",
            import.module,
            import.name,
            deep.imports.iter().map(|row| (&row.module, &row.name)).collect::<Vec<_>>()
        );
    }
    assert!(lexer.imports.iter().any(|row| row.module == "std.thread" && row.name == "sleep"));
}
