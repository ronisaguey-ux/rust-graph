//! A bare `mut` argument in a macro's token tree is the empty constant.
//!
//! core slice/iter.rs: `iterator! {struct IterMut -> *mut T, &'a mut T, mut,
//! {mut}, as_mut, each_mut, {}}`. The one-pass reader splits the tree at its
//! commas and writes an argument with no value as `0`; the CST dropped the
//! lone `mut` as a keyword, so its value held one constant fewer. `*mut T`
//! keeps `mut` as a modifier.
//!
//! What is pinned: both readers write the same number of constants for the
//! macro's line.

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

const SRC: &str = "fn f() {\n    iterator! {struct IterMut -> *mut T, mut, {mut}, as_mut, {}};\n    g(1);\n}\n";

fn readers() -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("rs", SRC.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SRC.as_bytes(), language);
    let cst = deep_integration::parse_file(SRC.as_bytes(), Lang::Rust).expect("a Rust tree");
    (lexer, deep_facts::extract(SRC.as_bytes(), &cst, Lang::Rust))
}

/// The `0` atoms in the events written for line 2.
fn constants(facts: &facts::Facts) -> usize {
    let mut count = 0;
    for symbol in &facts.symbols {
        for event in symbol.events.split("[\"x\",2,").skip(1) {
            let bytes = event.as_bytes();
            let mut depth = 0i32;
            for (at, &byte) in bytes.iter().enumerate() {
                match byte {
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth < 0 {
                            break;
                        }
                    }
                    b'0' if at > 0 && matches!(bytes[at - 1], b'[' | b',') && matches!(bytes.get(at + 1), Some(b']' | b',')) => count += 1,
                    _ => {}
                }
            }
            return count;
        }
    }
    count
}

#[test]
fn rust_bare_mut_macro_argument_is_a_constant() {
    let (lexer, deep) = readers();
    assert_eq!(constants(&lexer), 3, "lexer events: {:?}", lexer.symbols.iter().map(|s| &s.events).collect::<Vec<_>>());
    assert_eq!(constants(&deep), constants(&lexer), "cst events: {:?}", deep.symbols.iter().map(|s| &s.events).collect::<Vec<_>>());
}
