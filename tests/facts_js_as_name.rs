//! `as` read as a variable.
//!
//! react-dom's `preload(href, as, options)` and @auth/core's `const as = …`
//! use `as` as a name. The lexer dropped it as TypeScript's cast keyword and
//! the CST, where `as` keeps its keyword kind, dropped it as layout, so each
//! side lost a different argument and the file fell back. A real alias or
//! cast (`* as ns`, `{ a as b }`) still binds what follows it.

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
fn as_variable_is_a_name() {
    for source in [
        "function preload(href, as, options) {\n  if (\"image\" === as) {\n    f(as);\n  }\n  previousDispatcher.L(href, as, options);\n  var x = as;\n}\n",
        "async function handle(o) {\n  const as = await discover(o);\n  const params = o.grant(as, client, check(params));\n  const tenantId = as.issuer.match(re)[1];\n  return params;\n}\n",
        // Aliases keep `as` a keyword.
        "import * as ns from './ns';\nimport { a as b } from './a';\nexport { b as c };\nfunction run() {\n  return ns.go(b);\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
