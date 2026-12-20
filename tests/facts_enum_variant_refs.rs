//! An enum case is a member of its enum.
//!
//! `enum State { case active }` declares `State.active`, but the readers walk
//! the enum body as statements and the row was never written. The member rows
//! are pinned here for the three families that spell variants this way.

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
