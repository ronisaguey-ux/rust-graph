//! A `require` in a method body that holds an inner block before it.
//!
//! node lib/internal/encoding.js:596: inside `[inspect](depth, opts) {` of an
//! object passed to `ObjectGetOwnPropertyDescriptors`, an `if (…) { … }` closes
//! before `const { inspect } = require(…)`. The lexer's body check kept only the
//! innermost `) {`, so the closed `if` made the method look closed too and the
//! import was filed under the outer target `sharedProperties`.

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
fn a_require_in_a_method_body_is_not_the_outer_binding() {
    let source = "const sharedProperties = ObjectGetOwnPropertyDescriptors({\n  [inspect](depth, opts) {\n    if (opts.showHidden) {\n      obj[kFlags] = this[kFlags];\n    }\n    const { inspect } = require('internal/util/inspect');\n    return inspect(obj);\n  },\n});\n";
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    assert!(
        !lexer.imports.iter().any(|import| import.alias == "sharedProperties"),
        "the outer target is not an import alias: {:?}",
        lexer.imports
    );
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
}
