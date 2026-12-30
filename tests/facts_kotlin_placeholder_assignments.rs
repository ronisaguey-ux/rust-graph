//! Kotlin malformed placeholder assignments: `isStatic = <is_static>`.
//!
//! The `<...>` value is not valid Kotlin, but both readers must agree on the
//! line's assignment event and must keep the next line separate.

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
        out.push_str(&symbol.events);
    }
    out
}

fn both(source: &str) -> (String, String) {
    let language = langs::by_content("kt", source.as_bytes()).expect("a Kotlin row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Kotlin).expect("a Kotlin tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Kotlin);
    (events(&lexer), events(&deep))
}

#[test]
fn kotlin_placeholder_assignment_matches_the_lexer() {
    let rows = [
        (
            "newline separates the next statement",
            "fun f() {\n    isStatic = <is_static>\n    baseName = \"shared\"\n}\n",
        ),
        ("isolated placeholder", "fun f() {\n    x = <y>\n}\n"),
        ("semicolon-separated statements", "fun f() {\n    x = <y>; z = 1\n}\n"),
    ];
    for (label, source) in rows {
        let (lexer, deep) = both(source);
        assert_eq!(lexer, deep, "{label}:\n  lexer {lexer}\n  cst   {deep}");
    }
}

#[test]
fn kotlin_placeholder_value_call_is_kept() {
    let source = "fun f() {\n    x = <foo()>\n    baseName = \"shared\"\n}\n";
    let (lexer, deep) = both(source);
    assert_eq!(lexer, deep, "lexer {lexer}\n cst {deep}");
    assert!(lexer.contains("[\"a\",2,[\"x\"],[\"c\",0,0,[]],0]"), "{lexer}");
}

#[test]
fn valid_comparisons_and_generic_calls_are_untouched() {
    let source = "fun f(a: Int, b: Int) {\n    x = a < b\n    y = Foo<Bar>()\n}\n";
    let (lexer, deep) = both(source);
    assert_eq!(lexer, deep, "lexer {lexer}\n cst {deep}");
    assert!(deep.contains("[\"a\",2,[\"x\"],[\"m\",[[\"n\",\"a\"],[\"n\",\"b\"]]],0]"), "{deep}");
    assert!(deep.contains("[\"a\",3,[\"y\"],[\"c\",0,0,[]],0]"), "{deep}");
}

#[test]
fn kotlin_placeholder_assignment_in_a_script_lambda_is_not_lost() {
    let source = "kotlin {\n    listOf(1).forEach {\n        it.binaries.framework {\n            isStatic = <is_static>\n            baseName = \"shared\"\n        }\n    }\n}\n";
    let (lexer, deep) = both(source);
    for (reader, text) in [("lexer", &lexer), ("cst", &deep)] {
        assert!(text.contains("[\"a\",4,[\"isStatic\"],[\"n\",\"is_static\"],0]"), "{reader}: {text}");
        assert!(text.contains("[\"a\",5,[\"baseName\"],0,0]"), "{reader}: {text}");
    }
}
