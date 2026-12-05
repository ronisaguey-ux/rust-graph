//! An object pattern binds no class from its value.
//!
//! corpus45-large index-*.iife.js: `const{user:t,activeSubscription:n}=Uo();`
//! and `var {user: t} = Uo()`. target_path cut the pattern at its first `:`
//! as if it were a type annotation, so the lexer recorded a variable `user`
//! of class `Uo`; the CST declares `t`, `n` and binds no class to them.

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
fn an_object_pattern_binds_no_class_from_its_value() {
    for head in ["var {user: t} = Uo();", "const{user:t,activeSubscription:n}=Uo();"] {
        let source = format!("function Z() {{\n  {head}\n  return t;\n}}\n");
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        assert!(lexer.vars.iter().all(|(name, _)| name != "user"), "{head}: a pattern key was bound as a variable");
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{head}: {}", verdict.detail());
    }
}
