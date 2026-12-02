//! A function assigned to a keyword-named property takes the property's name.
//!
//! corpus45-large tswebextension.js (bowser): `t.getResult=function(){…},
//! t.satisfies=function(e){…}`. In a comma expression the CST names the
//! function from the assignment's target through last_name, which reads only
//! identifier leaves; `satisfies` (and `as`) after `.` is a keyword leaf, so
//! the function was named `t` while the lexer named it `satisfies`.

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
fn a_keyword_property_names_its_function_in_a_comma_expression() {
    for name in ["satisfies", "as"] {
        let source = format!("var t = {{}};\nt.g = function () {{}}, t.{name} = function (e) {{}};\n");
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        assert!(deep.symbols.iter().any(|symbol| symbol.name == name), "{name}: the CST did not name the function");
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{name}: {}", verdict.detail());
    }
}
