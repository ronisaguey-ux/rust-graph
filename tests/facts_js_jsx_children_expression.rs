//! A JavaScript `return` of a JSX element whose children hold an expression.
//!
//! corpus45-large 45fad83e-edit.js (1583 LOC lost) and 6991c29f-index.js: a
//! function that returns `<div>{a}</div>`. The brace of `{a}` sits in the
//! element's children, but the statement splitter read it as a block, so the
//! return became three statements (`return <div`, `{a}`, `</div>`) that the CST
//! never writes. With a statement before the return, the extra rows stole the
//! pairing and the whole file fell back on `DifferentialNameValue`.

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
fn a_jsx_child_expression_keeps_the_return_one_statement() {
    for source in [
        // The failing shape: a statement before the return.
        "function f(a) {\n  var x = a;\n  return <div>{x}</div>;\n}\n",
        "function f(a) {\n  var x = a;\n  return <style>{x}</style>;\n}\n",
        "function f(a) {\n  a = 1;\n  return <div className={a}>{a}</div>;\n}\n",
        "function f(a) {\n  var x = a;\n  return <div>{x}{a}</div>;\n}\n",
        "function f(a) {\n  var x = a;\n  return <div><span>{x}</span></div>;\n}\n",
        "function f(a) {\n  var x = a;\n  return <div>{a ? x : 0}</div>;\n}\n",
        // The shapes that already paired, kept so the fix cannot regress them.
        "function f(cssOutput) {\n  return <div>{cssOutput}</div>;\n}\n",
        "function f(a) {\n  return a ? <div>{a}</div> : 0;\n}\n",
        "function f(a) {\n  return (<div>{a}</div>);\n}\n",
        "function f(a) {\n  return <div />;\n}\n",
        "function f(a) {\n  return a < b;\n}\n",
    ] {
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}
