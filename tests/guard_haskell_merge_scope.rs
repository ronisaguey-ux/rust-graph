//! Haskell merges: a lexer call must not be scoped to placeholder calls.
//!
//! The Haskell deep reader files no call shapes (`calls: &[]`): an
//! expression becomes a merge of the names on its line, padded with
//! placeholder calls (`c(0;[0])`) that have no receiver and no argument.
//! The guard scopes a lexer `c:` value to the call atoms of a deep merge
//! so a loose name cannot stand in for a dropped call argument. Against
//! placeholders that scope contains no name at all, so every name the
//! merge plainly carries reads as lost - the dominant clause of the
//! Haskell audit (`W f <*> W v = W (f v)`: lexer `c(0;[c(0;[n:v])])`,
//! deep `m:[n:W,n:f,n:v,0,...,c(0;[0]),...]`). Where the scoped pool
//! names nothing, the merge itself is the record to compare against.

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
    let language = langs::by_content("hs", source.as_bytes()).expect("a Haskell row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Haskell).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Haskell)
}

fn all_events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.events);
    }
    out
}

#[test]
fn a_haskell_call_inside_a_merge_is_not_a_lost_name() {
    let source = "module A where\nnewtype W m = W m\ninstance Applicative (W m) where\n    pure = W\n    W f <*> W v = W (f v)\n";
    let lexer = lexer_facts(source);
    let deep = deep_facts(source);

    // Preconditions, in the readers' own event JSON: the lexer files the
    // application as a call, the CST files the line as a merge.
    assert!(all_events(&lexer).contains(r#"["c",0,0,"#), "lexer call: {}", all_events(&lexer));
    assert!(all_events(&deep).contains(r#"["m",["#), "deep merge: {}", all_events(&deep));

    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "names loose in the merge are not lost: {verdict:?}");
}
