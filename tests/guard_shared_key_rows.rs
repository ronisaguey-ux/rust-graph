//! Two CST symbols that share a key keep their own rows in the guard.
//!
//! corpus45-large index-sbaB5ldA.iife.js (x3), line 212: `const o=` in three
//! functions of one minified line gave the ids `o`, `o@1` and `o@1`. The
//! guard cached each CST symbol's rows by key, so the last `o@1` was compared
//! with the rows of the one before it and its own statements were reported
//! lost while they sat in the record.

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

#[test]
fn a_second_symbol_with_the_same_key_brings_its_own_rows() {
    let source = "(function(n){})(q);function rd(){const o=()=>{t()};}function sd(){const o=()=>{t()};}function Go(){const o=function(){let d=l.store;return d};return o}\n";
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let mut deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    // add_symbol now numbers a third `o` on a line (`o@1#2`), but a key can
    // still repeat through a reader that pushes its own rows, so the shared
    // key is restored here to keep the guard's side of it covered.
    let keys: Vec<String> = deep.symbols.iter().filter(|row| row.name == "o").map(|row| row.key.clone()).collect();
    assert_eq!(keys, ["o", "o@1", "o@1#2"], "add_symbol numbers the third");
    for row in deep.symbols.iter_mut().filter(|row| row.key == "o@1#2") {
        row.key = "o@1".to_string();
    }
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
