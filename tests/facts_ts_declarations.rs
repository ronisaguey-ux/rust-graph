//! TypeScript declaration forms as facts.
//!
//! An enum member, a namespace member and an ambient declaration each have an
//! owner a reference can bind to. These rows pin the member rows, the resolved
//! paths and the negative case (a member the enum never declares).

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

fn extract(source: &str) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::TypeScript).expect("a TypeScript tree");
    deep_facts::extract(source.as_bytes(), &cst, Lang::TypeScript)
}

fn has_member(record: &facts::Facts, owner: &str, name: &str) -> bool {
    record.symbols.iter().any(|symbol| symbol.owner == owner && symbol.name == name)
}

/// Every call path in the record, the module's included.
fn call_paths(record: &facts::Facts) -> Vec<String> {
    record.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone())).collect()
}

/// Resolve `path` as a call written in the record's module symbol, against the
/// record's own file.
fn resolves(record: &facts::Facts, path: &str) -> Option<String> {
    struct NoImports;
    impl resolve::ImportSource for NoImports {
        fn imports_of(&mut self, _file: u32) -> std::rc::Rc<Vec<facts::Import>> {
            std::rc::Rc::new(Vec::new())
        }
        fn bases_of(&mut self, _file: u32, _class: &str) -> Vec<String> {
            Vec::new()
        }
    }
    let mut idx = index::Index::default();
    idx.add_file("f.ts", record);
    idx.seal();
    let symbol = record.symbols.iter().find(|symbol| symbol.name.is_empty())?;
    let mut source = NoImports;
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    match resolver.call_at(path, symbol, 0, 0, record, resolve::Scope::default()) {
        resolve::Outcome::Bound(bound) => Some(idx.id(&bound.row).to_string()),
        _ => None,
    }
}

#[test]
fn enum_members_are_references() {
    for source in [
        "enum E { A, B = 'b' }\nconst x = E.A;\n",
        "const enum E { A, B }\nconst x = E.A;\n",
    ] {
        let record = extract(source);
        assert!(has_member(&record, "E", "A"), "E.A is missing: {source:?}");
        assert!(has_member(&record, "E", "B"), "E.B is missing: {source:?}");
        assert!(resolves(&record, "E.A").is_some(), "E.A did not bind: {source:?}");
    }
}

#[test]
fn a_switch_on_an_enum_references_each_case() {
    let record = extract("enum E { A, B }\nfunction f(e: E) {\n  switch (e) {\n    case E.A: return 1;\n    case E.B: return 2;\n  }\n}\n");
    let calls = call_paths(&record);
    assert!(calls.iter().any(|path| path == "E.A"), "case E.A is a reference: {calls:?}");
    assert!(calls.iter().any(|path| path == "E.B"), "case E.B is a reference: {calls:?}");
}

#[test]
fn a_namespace_owns_its_members() {
    let record = extract("namespace N {\n  export function f() {}\n}\nN.f();\n");
    assert!(has_member(&record, "N", "f"), "f is a member of N: {:?}", record.symbols.iter().map(|s| (&s.name, &s.owner)).collect::<Vec<_>>());
    assert!(resolves(&record, "N.f").is_some(), "N.f did not bind");
}

#[test]
fn a_nested_namespace_path_resolves() {
    let record = extract("namespace N {\n  export namespace M {\n    export function g() {}\n  }\n}\nN.M.g();\n");
    assert!(has_member(&record, "M", "g"), "g is a member of M");
    let bound = resolves(&record, "N.M.g");
    assert!(bound.as_deref().is_some_and(|id| id.ends_with("M.g")), "N.M.g did not reach M.g: {bound:?}");
}

#[test]
fn an_ambient_declaration_is_api() {
    let record = extract("declare function f(): void;\ndeclare class C { m(): void }\n");
    let visibility = |name: &str| record.symbols.iter().find(|symbol| symbol.name == name).map(|symbol| symbol.visibility);
    assert_eq!(visibility("f"), Some(facts::VIS_PUBLIC), "declare function is exported API");
    assert_eq!(visibility("C"), Some(facts::VIS_PUBLIC), "declare class is exported API");
}

#[test]
fn satisfies_names_a_type_and_keeps_the_value() {
    let record = extract("interface T { a: number }\nconst x = { a: 1 } satisfies T;\n");
    let calls = call_paths(&record);
    assert!(!calls.iter().any(|path| path == "T" || path.ends_with(".T")), "T is a type, not a call: {calls:?}");
    let events = record.symbols.iter().map(|symbol| symbol.events.as_str()).collect::<Vec<_>>().join(",");
    assert!(events.contains("[\"a\",2,[\"x\"]"), "x is the assigned value: {events}");
    assert!(events.contains("[\"n\",\"T\"]"), "T is still named as the type: {events}");
}

#[test]
fn a_member_that_does_not_exist_stays_unresolved() {
    let record = extract("enum E { A }\nconst y = E.DOES_NOT_EXIST;\n");
    assert!(!has_member(&record, "E", "DOES_NOT_EXIST"), "the enum did not declare it");
    assert_eq!(resolves(&record, "E.DOES_NOT_EXIST"), None, "a missing member resolves to nothing");
}
