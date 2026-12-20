//! Type-level references in TypeScript.
//!
//! A named type written in a type position is recorded on the enclosing
//! declaration's bases, never as a call: a type-only reference must not make a
//! value symbol look called. Utility type arguments are references; the string
//! key of `Pick<T, 'k'>` is not, which is pinned as the honest behaviour.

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

fn bases_of<'a>(record: &'a facts::Facts, name: &str) -> &'a [String] {
    record.symbols.iter().find(|symbol| symbol.name == name).map(|symbol| symbol.bases.as_slice()).unwrap_or(&[])
}

fn has_base(record: &facts::Facts, owner: &str, base: &str) -> bool {
    bases_of(record, owner).iter().any(|name| name == base)
}

/// The last segment of every call path in the record.
fn call_leaves(record: &facts::Facts) -> Vec<String> {
    record
        .symbols
        .iter()
        .flat_map(|symbol| symbol.calls.iter())
        .map(|call| call.path.rsplit('.').next().unwrap_or(&call.path).to_string())
        .collect()
}

#[test]
fn heritage_names_are_references() {
    let record = extract("interface A extends B {}\nclass C implements I {}\nclass D extends E {}\n");
    assert!(has_base(&record, "A", "B"), "interface A extends B: {:?}", bases_of(&record, "A"));
    assert!(has_base(&record, "C", "I"), "class C implements I: {:?}", bases_of(&record, "C"));
    assert!(has_base(&record, "D", "E"), "class D extends E: {:?}", bases_of(&record, "D"));
}

#[test]
fn type_alias_and_constraint_names_are_references() {
    let record = extract(
        "type X = Y | Z;\ntype K = keyof U;\ntype V = typeof v;\ntype C2 = A extends B ? C : D;\nfunction f<T extends Base>(x: T) { return x; }\n",
    );
    for (owner, base) in [("X", "Y"), ("X", "Z"), ("K", "U"), ("V", "v"), ("C2", "A"), ("C2", "B"), ("C2", "C"), ("C2", "D"), ("f", "Base")] {
        assert!(has_base(&record, owner, base), "{owner} references {base}: {:?}", bases_of(&record, owner));
    }
}

#[test]
fn utility_type_arguments_are_references() {
    let record = extract("type P = Partial<T>;\ntype Q = Pick<T, 'k'>;\ntype R = Record<K, V>;\ntype S = Omit<T, 'k'>;\n");
    for (owner, base) in [("P", "T"), ("Q", "T"), ("R", "K"), ("R", "V"), ("S", "T")] {
        assert!(has_base(&record, owner, base), "{owner} references {base}: {:?}", bases_of(&record, owner));
    }
    // The key of `Pick<T, 'k'>` is a string literal, not a type reference.
    assert!(!has_base(&record, "Q", "k"), "a string key is not a reference: {:?}", bases_of(&record, "Q"));
}

#[test]
fn interface_member_types_are_references() {
    let record = extract("interface I2 {\n  foo: Bar;\n  foo(): Baz;\n}\n");
    assert!(has_base(&record, "I2", "Bar"), "a property type: {:?}", bases_of(&record, "I2"));
    assert!(has_base(&record, "I2", "Baz"), "a method return type: {:?}", bases_of(&record, "I2"));
}

#[test]
fn a_type_reference_never_calls_a_value_symbol() {
    let record = extract("function Foo() {}\nlet x: Foo;\n");
    let calls = call_leaves(&record);
    assert!(!calls.iter().any(|name| name == "Foo"), "a type position made Foo a call: {calls:?}");
    // The type name is still a reference of the type channel.
    assert!(record.symbols.iter().any(|symbol| symbol.bases.iter().any(|base| base == "Foo")), "the type name is recorded");
}
