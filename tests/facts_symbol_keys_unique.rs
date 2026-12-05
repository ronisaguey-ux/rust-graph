//! A symbol key is unique within the file, in both readers.
//!
//! A minified line holding three functions of one name (`const o=` in three
//! functions, or three anonymous callbacks) suffixed `@line` once, so the
//! third repeated the second's key and the graph merged two symbols under one
//! id: corpus45-large javascript held 1,136 duplicate ids, 920 of them
//! `<anonymous>@N@N`.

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

fn keys(source: &str) -> (Vec<String>, Vec<String>) {
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    (lexer.symbols.iter().map(|row| row.key.clone()).collect(), deep.symbols.iter().map(|row| row.key.clone()).collect())
}

#[test]
fn a_third_symbol_of_one_name_on_a_line_gets_its_own_key() {
    for (source, want) in [
        (
            "f(function(){a()},function(){b()},function(){c()},function(){d()});\n",
            &["<module>", "<anonymous>@1", "<anonymous>@1@1", "<anonymous>@1@1#2", "<anonymous>@1@1#3"][..],
        ),
        (
            "function rd(){const o=()=>{t()};}function sd(){const o=()=>{t()};}function Go(){const o=function(){return 1};return o}\n",
            &["<module>", "rd", "o", "sd", "o@1", "Go", "o@1#2"][..],
        ),
    ] {
        let (lexer, deep) = keys(source);
        let named = |all: &[String]| all.iter().map(|key| if key.is_empty() { "<module>".to_string() } else { key.clone() }).collect::<Vec<_>>();
        assert_eq!(named(&deep), want, "CST keys for {source}");
        assert_eq!(named(&lexer), want, "lexer keys for {source}");
    }
}
