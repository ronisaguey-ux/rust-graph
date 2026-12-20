//! Destructuring member reads and optional chaining references.
//!
//! `const { foo } = obj` reads `obj.foo`, `{ a: b }` reads `obj.a`, and a
//! nested pattern reads the whole path. An array pattern binds elements but
//! names no member, a rest element is not a member, and a missing member stays
//! unresolved. Optional chaining names the same member as the plain form, and
//! `obj?.()` references `obj`.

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
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;

fn record(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript)
}

struct NoImports;

impl resolve::ImportSource for NoImports {
    fn imports_of(&mut self, _file: u32) -> std::rc::Rc<Vec<facts::Import>> {
        std::rc::Rc::new(Vec::new())
    }

    fn bases_of(&mut self, _file: u32, _class: &str) -> Vec<String> {
        Vec::new()
    }
}

/// Every call the resolver binds, as (spelled path, row id, strategy).
fn bound_calls(record: &facts::Facts) -> Vec<(String, String, &'static str)> {
    let mut index = index::Index::default();
    index.add_file("destructure.js", record);
    index.seal();
    let mut imports = NoImports;
    let mut resolver = resolve::Resolver::new(&index, &mut imports);
    let mut out = Vec::new();
    for symbol in &record.symbols {
        for (position, call) in symbol.calls.iter().enumerate() {
            if let resolve::Outcome::Bound(bound) =
                resolver.call_at(&call.path, symbol, position, 0, record, resolve::Scope::default())
            {
                out.push((call.path.clone(), index.id(&bound.row), bound.strategy));
            }
        }
    }
    out
}

#[test]
fn object_destructuring_reads_its_members() {
    let shorthand = record("const obj = { foo() { return 1; } };\nconst { foo } = obj;\n");
    assert!(
        bound_calls(&shorthand).iter().any(|(path, id, _)| path == "obj.foo" && id.ends_with(":foo")),
        "shorthand did not read obj.foo: {:?}",
        bound_calls(&shorthand)
    );

    let renamed = record("const obj = { a() { return 1; } };\nconst { a: b } = obj;\n");
    assert!(
        bound_calls(&renamed).iter().any(|(path, _, _)| path == "obj.a"),
        "rename did not read obj.a: {:?}",
        bound_calls(&renamed)
    );
    assert!(renamed.symbols[0].events.contains("\"b\""), "the rename did not bind b: {:?}", renamed.symbols[0].events);

    let nested = record("const obj = { a: { b() { return 1; } } };\nconst { a: { b } } = obj;\n");
    assert!(
        bound_calls(&nested).iter().any(|(path, _, _)| path == "obj.a.b"),
        "nested pattern did not read obj.a.b: {:?}",
        bound_calls(&nested)
    );
}

#[test]
fn array_destructuring_names_no_member() {
    let record = record("function arr() { return []; }\nconst [first, ...rest] = arr();\n");
    let bound = bound_calls(&record);
    assert!(bound.iter().any(|(path, _, _)| path == "arr"), "the value call did not bind: {bound:?}");
    assert!(!bound.iter().any(|(_, id, _)| id.ends_with(":first") || id.ends_with(":rest")), "{bound:?}");
}

#[test]
fn optional_chaining_names_the_same_member() {
    let chained = record(
        "const obj = { foo() { return 1; } };\nobj?.foo();\nobj?.foo;\nobj?.[\"foo\"];\n",
    );
    let bound = bound_calls(&chained);
    assert_eq!(
        bound.iter().filter(|(path, _, _)| path == "obj.foo").count(),
        3,
        "the three optional forms did not all reference foo: {bound:?}"
    );

    let callable = record("function obj() { return 1; }\nobj?.();\n");
    assert!(
        bound_calls(&callable).iter().any(|(path, id, _)| path == "obj" && id.ends_with(":obj")),
        "obj?.() did not reference obj: {:?}",
        bound_calls(&callable)
    );
}

#[test]
fn a_for_of_pattern_reads_the_item_member() {
    let record = record("const items = [{ id() { return 1; } }];\nfor (const { id } of items) { id(); }\n");
    assert!(
        bound_calls(&record).iter().any(|(path, _, _)| path == "items.id"),
        "the loop pattern did not read items.id: {:?}",
        bound_calls(&record)
    );
}

#[test]
fn a_missing_member_and_a_rest_element_stay_unbound() {
    let record = record("const obj = {};\nconst { missing } = obj;\nconst [x, ...rest] = arr;\n");
    let bound = bound_calls(&record);
    assert!(!bound.iter().any(|(path, _, _)| path == "obj.missing"), "{bound:?}");
    assert!(!bound.iter().any(|(_, id, _)| id.ends_with(":rest")), "{bound:?}");
}

#[test]
fn a_destructured_parameter_invents_no_member() {
    let record = record("function f({ x }) { return x; }\n");
    assert!(!record.symbols.iter().any(|symbol| symbol.name == "x"), "a parameter pattern became a symbol");
}
