//! `ref` and `mut` before a shorthand field do not make a pattern a block.
//!
//! rayon's lib.rs: `let ThreadPoolBuilder {\n ref num_threads, …\n} = *self;`.
//! The lexer decides struct pattern or block by the word behind the brace and
//! what follows it; `ref num_threads,` gave it `ref` then a name, so the brace
//! was read as a block, `} = *self;` became a statement of its own on the
//! closing line, and the destructuring lost its targets.
//!
//! What is pinned is that the lexer binds the fields as targets and writes
//! no event on the closing line.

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

use pipeline::gate::*;

use deep_integration::Lang;
use facts::Facts;

fn events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.name);
        out.push(' ');
        out.push_str(&symbol.events);
        out.push('\n');
    }
    out
}

fn both(source: &str) -> (String, String) {
    let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
    (events(&lexer), events(&deep))
}

const SRC: &str = "fn fmt(b: &mut B) {\n    let B {\n        ref a,\n        ref mut c,\n        mut d,\n    } = *b;\n    g(a, c, d);\n}\n";

#[test]
fn rust_ref_field_pattern_is_not_a_block() {
    let (lexer, deep) = both(SRC);
    assert!(!lexer.contains("[\"x\",6,"), "the closing line was read as a statement: {lexer}");
    for name in ["\"a\"", "\"c\"", "\"d\""] {
        assert!(lexer.contains(name), "the lexer lost the binding {name}: {lexer}");
        assert!(deep.contains(name), "the cst lost the binding {name}: {deep}");
    }
}
