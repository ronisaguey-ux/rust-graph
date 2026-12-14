//! A JavaScript variable called `async`.
//!
//! @babel/types builders/generated/lowercase.js:495, gensync index.js:148,163:
//! `validate(defs.async, node, "async", async)` passes a variable named
//! `async`, and `async.name.replace(…)` calls through one. Both readers took
//! the word for the modifier: the lexer wrote the argument as the constant 0
//! and lost the receiver of the chain, and the CST dropped the argument from
//! the call. Each file fell back on the call it could not pair.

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
fn an_async_variable_is_a_name_to_both_readers() {
    for source in [
        // The failing shapes.
        "function f(node, defs) {\n  validate(defs.async, node, \"async\", async);\n}\n",
        "function f(async) {\n  x = async.name.replace(/Async$/, \"\");\n}\n",
        "function f(a) {\n  y = [a, async];\n  if (async && async.name) g(async);\n  return async;\n}\n",
        "const o = { async: async, b: async };\n",
        // The modifier, kept so the fix cannot regress it.
        "async function f(a) {\n  const g = async (x) => await x;\n  const h = async x => x;\n  q(async () => { await a(); });\n  r(async function* () {});\n  return async(cb);\n}\n",
        "class A {\n  async get(a) { return a; }\n  async *gen() { yield 1; }\n  static async run() { return 2; }\n}\n",
        "const o = { async m() { return 1; }, async: 2 };\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}

#[test]
fn a_generic_async_arrow_is_not_a_call_in_ts() {
    let source = "export class C {\n  f(cb: () => unknown) {\n    return async <TResult, TResponse>(result: TResult, res: TResponse) => {\n      return await this.r.render(result, res);\n    };\n  }\n}\n";
    let language = langs::by_content("ts", source.as_bytes()).expect("a TypeScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("a TypeScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
}
