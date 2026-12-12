//! A loop initialiser whose operand assigns.
//!
//! react.development.js:411 (and react.react-server.development.js:373):
//! `for (i === children.entries && (didWarnAboutMaps || console.warn(…),
//! (didWarnAboutMaps = !0)), children = i.call(children), i = 0; …)`. The first
//! part is an expression; the lexer split it at the `=` nested in its
//! parentheses and bound `didWarnAboutMaps` on the `for` line, an event the CST
//! never writes, so the file fell back.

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
fn a_nested_assignment_does_not_make_a_loop_init_part_an_assignment() {
    for source in [
        "function m(children, i, w) {\n  for (\n    i === children.entries &&\n      (w ||\n        console.warn(\"x\"),\n      (w = !0)),\n      children = i.call(children),\n      i = 0;\n    !(n = children.next()).done;\n  )\n    g(n);\n}\n",
        "function m(c, i, w) {\n  for (i === c && (w = !0), i = 0; i < 3; i++) g(i);\n}\n",
        // The initialisers that already paired.
        "function m(o) {\n  for (var a = 1, b = f(2); a < b; a++) g(a);\n  for (x = [1, 2], y = { k: 1 }; x; ) g(x);\n  for (let k in o) g(k);\n  for (f(), j = 0; ; ) g(j);\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
