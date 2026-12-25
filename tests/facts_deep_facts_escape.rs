//! Names copied out of source text are JSON strings, not raw spans.
//!
//! Every event is JSON, so a backslash or a quote in a name taken from the
//! source has to be escaped: an atom spliced between two quotes (a C#
//! initialiser member, a Perl module path) used to copy the text raw and an
//! invalid escape broke every consumer of the facts.
//!
//! What is pinned: every backslash in an event is a JSON escape.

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
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;

fn assert_escaped(source: &str, lang: Lang) {
    let cst = deep_integration::parse_file(source.as_bytes(), lang).expect("a tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, lang);
    for symbol in &deep.symbols {
        let mut chars = symbol.events.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                continue;
            }
            let next = chars.next().expect("a backslash is never the last character");
            assert!(
                matches!(next, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't' | 'u'),
                "invalid JSON escape \\\\{next} in {}: {} ({source})",
                symbol.name,
                symbol.events
            );
        }
    }
}

#[test]
fn a_csharp_initialiser_member_stays_valid_json() {
    let source = "class C { void M() { var x = new T { a = 1, b = 2 }; } }\n";
    assert_escaped(source, Lang::CSharp);
}

#[test]
fn a_perl_module_path_stays_valid_json() {
    let source = "package Foo::Bar;\n1;\n";
    assert_escaped(source, Lang::Perl);
}

/// A macro token tree and a regex raw string carry backslashes of their own.
#[test]
fn a_rust_macro_argument_and_raw_string_stay_valid_json() {
    let source = "fn f() {\n    m!(a { b: c, .. });\n    let r = rx!(r\"a|b\\.c d)|g\");\n}\n";
    assert_escaped(source, Lang::Rust);
}
