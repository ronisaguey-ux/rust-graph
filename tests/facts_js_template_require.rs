//! A `require` written as or inside a template literal.
//!
//! node lib/internal/main/print_help.js:50: `helpText: \`'${require('path').delimiter}'…\``
//! sits in a template's hole inside `const envVars = new SafeMap(…)`. The CST
//! took it as the statement's module and filed the whole declaration as an
//! import of `path` with no assignment event; the lexer reads the template as
//! one string. next dist/server/app-render/action-handler.js:618:
//! ``require(`./react-server.node`)`` has no hole, and is the module both ways.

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
fn a_template_require_is_read_by_its_text() {
    for source in [
        "const envVars = new SafeMap([\n  ['NODE_PATH', { helpText: `'${require('path').delimiter}'-separated list ` +\n    'of directories' }],\n]);\n",
        "function f() {\n  const { a, b } = require(`./react-server.node`);\n  return a(b);\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
