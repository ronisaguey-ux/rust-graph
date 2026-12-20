//! TypeScript value/type separation at the fact level.
//!
//! The graph has no type/value distinction on a reference row: an import binds
//! one name and a call edge names one target. These rows pin what the two
//! readers honestly do, so a type-only import cannot pass for a value one and
//! a type position cannot invent a call.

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

fn both(source: &str) -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("ts", source.as_bytes()).expect("a TypeScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("a TypeScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript);
    (lexer, deep)
}

/// The local names an import binds, in source order.
fn bound(f: &facts::Facts) -> Vec<&str> {
    f.imports
        .iter()
        .filter(|import| import.kind != facts::IMPORT_STAR)
        .map(|import| import.alias.as_str())
        .collect()
}

/// The last segment of every call path.
fn call_leaves(f: &facts::Facts) -> Vec<&str> {
    f.symbols
        .iter()
        .flat_map(|symbol| symbol.calls.iter())
        .map(|call| call.path.rsplit('.').next().unwrap_or(&call.path))
        .collect()
}

#[test]
fn a_type_only_import_binds_no_value() {
    for source in [
        "import type { X } from './x';\n",
        "import { type X } from './x';\n",
        "import type Foo from './x';\n",
        "export type { X } from './x';\n",
    ] {
        let (lexer, deep) = both(source);
        for (label, f) in [("lexer", &lexer), ("deep", &deep)] {
            let bound = bound(f);
            assert!(
                !bound.iter().any(|name| matches!(*name, "X" | "Foo")),
                "{label} bound a type-only import as a value in {source:?}: {bound:?}"
            );
        }
    }
}

#[test]
fn a_plain_import_used_only_as_a_type_still_binds() {
    let source = "import { X } from './x';\nlet a: X;\n";
    let (lexer, deep) = both(source);
    assert!(bound(&lexer).contains(&"X"), "the lexer keeps the value import: {:?}", bound(&lexer));
    assert!(bound(&deep).contains(&"X"), "the CST keeps the value import: {:?}", bound(&deep));
}

#[test]
fn a_member_really_named_type_keeps_its_binding() {
    for (source, expected) in [
        ("import { type } from './x';\n", "type"),
        ("import { type as t } from './x';\n", "t"),
    ] {
        let (lexer, _deep) = both(source);
        assert!(bound(&lexer).contains(&expected), "{source:?}: {:?}", bound(&lexer));
    }
    let (lexer, deep) = both("import { type X, Y } from './x';\n");
    assert_eq!(bound(&lexer), vec!["Y"], "only the value specifier binds");
    assert_eq!(bound(&deep), vec!["Y"], "only the value specifier binds");
}

#[test]
fn a_type_position_never_names_a_call() {
    let sources = [
        "class Foo {}\nlet a: Foo;\n",
        "class Bar {}\nclass Baz {}\nfunction f(x: Bar): Baz { return x; }\n",
        "interface U {}\nfunction f<T extends U>(x: T) { return x as U; }\n",
        "class Qux {}\nconst y = 1 as Qux;\n",
    ];
    for source in sources {
        let (lexer, deep) = both(source);
        for (label, f) in [("lexer", &lexer), ("deep", &deep)] {
            let calls = call_leaves(f);
            for name in ["Foo", "Bar", "Baz", "U", "T", "Qux"] {
                assert!(!calls.contains(&name), "{label} made a type into a call {name} in {source:?}: {calls:?}");
            }
        }
    }
}

fn all_events(f: &facts::Facts) -> String {
    f.symbols.iter().map(|symbol| symbol.events.as_str()).collect::<Vec<_>>().join(",")
}

#[test]
fn a_value_use_is_a_target_event_beside_a_type_use() {
    // No type/value distinction exists on a reference row. What both readers
    // honestly write: a type annotation names the type in a value event, while
    // a value use is also an assignment target naming the symbol.
    let (lexer, deep) = both("class Foo {}\nlet a: Foo;\n");
    for (label, f) in [("lexer", &lexer), ("deep", &deep)] {
        let events = all_events(f);
        assert!(!events.contains("[\"a\","), "{label} made a type annotation an assignment: {events}");
    }
    let (lexer, deep) = both("class Foo {}\nlet a: Foo;\nconst x = Foo;\n");
    for (label, f) in [("lexer", &lexer), ("deep", &deep)] {
        let events = all_events(f);
        assert!(events.contains("[\"a\",3,") && events.contains("[\"n\",\"Foo\"]"), "{label} lost the value use of Foo: {events}");
    }
}
