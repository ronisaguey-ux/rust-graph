//! A JavaScript class named with a word TypeScript reserves.
//!
//! motion's size-rollup bundles: `class is extends Ye{…}` and `class as{…}`.
//! The grammar gives `is` and `as` their own keyword kind, the class
//! definition looked for an `identifier` child, and the class left the CST
//! record while the lexer kept it, so each bundle fell back on the symbol.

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
fn a_keyword_named_class_keeps_its_name() {
    for (source, name) in [
        ("class Ye {}\nclass is extends Ye{constructor(t){super(t)}}\n", "is"),
        ("class as{constructor(){this.members=[]}}\n", "as"),
        ("const A = class of { m() { return 1; } };\n", "of"),
        // An anonymous class is not named after its heritage clause.
        ("const B = class extends Array { m() { return 1; } };\n", "B"),
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        assert!(deep.symbols.iter().any(|symbol| symbol.name == name), "{source}: no {name} symbol");
        assert!(deep.symbols.iter().all(|symbol| symbol.name != "extends"), "{source}: a class named extends");
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
