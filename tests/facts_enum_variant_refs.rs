//! An enum case is a member, and a bare variant name names it.
//!
//! `enum State { case active }` declares `State.active`, but the readers walk
//! the enum body as statements and the row was never written. A reference
//! spelled `.active`, `active` or `State.active` then had nothing to bind to,
//! so the case looked unused. The member row and the bare-name fallback are
//! pinned here for the three families that spell variants this way.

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

fn extract(source: &str, lang: Lang) -> facts::Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), lang).expect("a tree");
    deep_facts::extract(source.as_bytes(), &cst, lang)
}

fn has_member(record: &facts::Facts, owner: &str, name: &str) -> bool {
    record.symbols.iter().any(|symbol| symbol.owner == owner && symbol.name == name)
}

/// Resolve `path` as a call written in the symbol `caller`, against the
/// record's own file.
fn resolve_in(record: &facts::Facts, file: &str, caller: &str, path: &str) -> Option<String> {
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
    idx.add_file(file, record);
    idx.seal();
    let symbol = record.symbols.iter().find(|symbol| symbol.name == caller)?;
    let mut source = NoImports;
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    match resolver.call_at(path, symbol, 0, 0, record, resolve::Scope::default()) {
        resolve::Outcome::Bound(bound) => Some(idx.id(&bound.row).to_string()),
        _ => None,
    }
}

const SWIFT: &str = "enum State {\n    case active\n    case idle\n}\nfunc f(s: State) {\n    switch s {\n    case .active:\n        work()\n    case .idle:\n        rest()\n    }\n}\n";
const RUST: &str = "enum E {\n    Foo,\n    Bar(u8),\n}\nfn f() {\n    let x = E::Foo;\n}\n";
const DART: &str = "enum MyEnum {\n  value,\n  other,\n}\nvoid f() {}\n";

#[test]
fn swift_enum_cases_are_members() {
    let record = extract(SWIFT, Lang::Swift);
    assert!(has_member(&record, "State", "active"), "State.active is missing");
    assert!(has_member(&record, "State", "idle"), "State.idle is missing");
}

#[test]
fn rust_enum_variants_are_members() {
    let record = extract(RUST, Lang::Rust);
    assert!(has_member(&record, "E", "Foo"), "E.Foo is missing");
    assert!(has_member(&record, "E", "Bar"), "E.Bar is missing");
}

#[test]
fn dart_enum_values_are_members() {
    let record = extract(DART, Lang::Dart);
    assert!(has_member(&record, "MyEnum", "value"), "MyEnum.value is missing");
    assert!(has_member(&record, "MyEnum", "other"), "MyEnum.other is missing");
}

#[test]
fn an_unqualified_swift_case_resolves_to_its_member() {
    let record = extract(SWIFT, Lang::Swift);
    assert_eq!(resolve_in(&record, "fixture.swift", "f", ".active").as_deref(), Some("fixture.swift:State.active"));
    assert_eq!(resolve_in(&record, "fixture.swift", "f", "active").as_deref(), Some("fixture.swift:State.active"));
}

#[test]
fn a_qualified_or_bare_rust_variant_resolves_to_its_member() {
    let record = extract(RUST, Lang::Rust);
    assert_eq!(resolve_in(&record, "fixture.rs", "f", "E.Foo").as_deref(), Some("fixture.rs:E.Foo"));
    assert_eq!(resolve_in(&record, "fixture.rs", "f", "Foo").as_deref(), Some("fixture.rs:E.Foo"));
}

#[test]
fn a_dart_enum_value_resolves_by_name() {
    let record = extract(DART, Lang::Dart);
    assert_eq!(resolve_in(&record, "fixture.dart", "f", "MyEnum.value").as_deref(), Some("fixture.dart:MyEnum.value"));
    assert_eq!(resolve_in(&record, "fixture.dart", "f", "value").as_deref(), Some("fixture.dart:MyEnum.value"));
}

#[test]
fn a_name_no_member_claims_stays_unknown() {
    let record = extract(SWIFT, Lang::Swift);
    assert_eq!(resolve_in(&record, "fixture.swift", "f", "missing"), None);
}
