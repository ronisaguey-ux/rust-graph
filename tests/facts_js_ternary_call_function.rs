//! A call in a ternary before an anonymous function expression.
//!
//! next's pages-api runtime has `return x ? new ReadableStream(o) : function
//! (...e) { … }(...r)`. The lexer read the ternary's `:` after the call as a
//! TS return type and opened the function's body as a symbol named after the
//! callee, which the CST, seeing an anonymous function, never has. A method
//! header keeps its name: `get(): T {` in a class body, `f(a) {` in an object.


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
fn a_call_in_a_ternary_names_no_function() {
    for source in [
        "function g() {\n  return x ? new ReadableStream({ start(e) { e.close(); } }) : y ? function (...e) { return 1; }(...z) : w;\n}\n",
        "function g() {\n  return x ? make(1) : function (e) { return e; }(z);\n}\n",
        "class R {\n  get readable() {\n    return null === this.response ? new ReadableStream({ start(e) { e.close(); } }) : this.response;\n  }\n}\n",
        "const o = {\n  f(a) {\n    return a ? g(a) : null;\n  }\n};\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
