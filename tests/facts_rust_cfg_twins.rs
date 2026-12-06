//! cfg-gated twins are two symbols of one name, each with its own key.
//!
//! serde_json map.rs: `#[cfg(not(feature = "preserve_order"))] type MapImpl
//! = BTreeMap<..>;` and `#[cfg(feature = "preserve_order")] type MapImpl =
//! IndexMap<..>;`. The rust augmenter recovers each `type` line and keyed both
//! `<module>.MapImpl`, so the graph had one id twice (11 in that file). The
//! twin `fn` / `struct` pairs were already keyed `name@line` by add_symbol.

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

const SOURCE: &str = "#[cfg(not(feature = \"x\"))]\ntype MapImpl<K, V> = BTreeMap<K, V>;\n#[cfg(feature = \"x\")]\ntype MapImpl<K, V> = IndexMap<K, V>;\n\n#[cfg(not(feature = \"x\"))]\nfn f() {}\n#[cfg(feature = \"x\")]\nfn f() {}\n\n#[cfg(not(feature = \"x\"))]\nstruct S;\n#[cfg(feature = \"x\")]\nstruct S;\n";

#[test]
fn cfg_gated_twin_type_aliases_keep_unique_keys() {
    let cst = deep_integration::parse_file(SOURCE.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SOURCE.as_bytes(), &cst, Lang::Rust);
    let rows: Vec<(&String, u32)> = deep.symbols.iter().map(|row| (&row.key, row.line)).collect();
    let mut keys: Vec<&String> = rows.iter().map(|(key, _)| *key).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), rows.len(), "a key repeats: {rows:?}");
    let aliases: Vec<u32> = deep.symbols.iter().filter(|row| row.name == "MapImpl").map(|row| row.line).collect();
    assert_eq!(aliases, vec![2, 4], "rows {rows:?}");
}

#[test]
fn the_readers_agree_on_cfg_gated_twins() {
    let language = langs::by_content("rs", SOURCE.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(SOURCE.as_bytes(), language);
    let cst = deep_integration::parse_file(SOURCE.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(SOURCE.as_bytes(), &cst, Lang::Rust);
    let verdict = pipeline::loses_in(&lexer, &deep, SOURCE);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
