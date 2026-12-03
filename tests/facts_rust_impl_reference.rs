//! `impl Trait for &'a Map<K, V>` is an impl of `Map`.
//!
//! serde_json map.rs: `impl<'de> IntoDeserializer<'de, Error> for &'de
//! Map<String, Value>`. The CST reader named a reference type by its last
//! name, so the impl became `Value` (a type argument) and its members were
//! owned by `Value`; the rust augmenter then recovered `Map` on that line
//! under the bare key `Map`, the struct's own id, and the graph merged the
//! two. The lexer already wrote `Map@5`.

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

const SOURCE: &str = "pub struct Map<K, V> {\n    map: K,\n}\n\nimpl<'de> Tr<'de> for &'de Map<String, Value> {\n    type D = Self;\n}\n\nimpl<'a> IntoIterator for &'a mut Map<String, Value> {\n    type Item = u8;\n}\n\nimpl Clone for Map<String, Value> {\n    fn clone(&self) -> Self { todo!() }\n}\n";

#[test]
fn an_impl_for_a_reference_is_named_by_the_referenced_type() {
    let cst = deep_integration::parse_file(SOURCE.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SOURCE.as_bytes(), &cst, Lang::Rust);
    let rows: Vec<(String, u32)> = deep.symbols.iter().skip(1).map(|row| (row.key.clone(), row.line)).collect();
    let mut keys: Vec<&String> = rows.iter().map(|(key, _)| key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), rows.len(), "a key repeats: {rows:?}");
    for (key, line) in &rows {
        assert!(!key.contains("Value"), "a type argument named a symbol: {key} at line {line}");
    }
    let maps: Vec<u32> = deep.symbols.iter().filter(|row| row.name == "Map").map(|row| row.line).collect();
    assert_eq!(maps, vec![1, 5, 9, 13], "rows {rows:?}");
}

#[test]
fn the_readers_agree_on_an_impl_for_a_reference() {
    let language = langs::by_content("rs", SOURCE.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SOURCE.as_bytes(), language);
    let cst = deep_integration::parse_file(SOURCE.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SOURCE.as_bytes(), &cst, Lang::Rust);
    let verdict = pipeline::loses_in(&lexer, &deep, SOURCE);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
