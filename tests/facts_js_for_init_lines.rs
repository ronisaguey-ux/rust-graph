//! A JavaScript `for` header files each declarator on its own line.
//!
//! corpus45-large index-aw5qox4K.iife.js (x3): `for(var o=u.stack.split(`
//! newline `),i=r.stack.split(` newline `),a=o.length-1,s=i.length-1;…)`.
//! The template literals hold the newlines, so `a` and `s` sit two lines
//! below the `for`. The CST files each declarator on its own line, as the
//! lexer already does for a plain `var` list; the lexer's loop header
//! stamped every part with the `for` line, out of the guard's one-line
//! window, once a second function on the line took the catch-all row.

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
fn a_for_header_declarator_two_lines_down_pairs_with_the_cst() {
    for source in [
        "var Is=1;function d(u,r){for(var o=u.split(`\n`),i=r.split(`\n`),a=o.length-1,s=i.length-1;1<=a;)s--;return a}function p(e){return d(e)}\n",
        "var Is=1;function d(u,r){for(var o=u.split(`x`),\ni=r.split(`x`),\na=o.length-1,s=i.length-1;1<=a;)s--;return a}function p(e){return d(e)}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
