//! TypeScript declaration merging and modifiers.
//!
//! Overload signatures and the implementation are one symbol, a second
//! `interface A` merges into the first, an abstract method is a member its
//! override can reference, and a member stays a member whatever its access
//! modifier. The negative is a signature with no implementation: it declares
//! no value.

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

fn symbols_named<'a>(record: &'a facts::Facts, name: &str) -> Vec<&'a facts::Symbol> {
    record.symbols.iter().filter(|symbol| symbol.name == name).collect()
}

fn has_member(record: &facts::Facts, owner: &str, name: &str) -> bool {
    record.symbols.iter().any(|symbol| symbol.owner == owner && symbol.name == name)
}

struct RecordSource<'a>(&'a facts::Facts);
impl resolve::ImportSource for RecordSource<'_> {
    fn imports_of(&mut self, _file: u32) -> std::rc::Rc<Vec<facts::Import>> {
        std::rc::Rc::new(self.0.imports.clone())
    }
    fn bases_of(&mut self, _file: u32, class: &str) -> Vec<String> {
        self.0
            .symbols
            .iter()
            .find(|symbol| symbol.name == class)
            .map(|symbol| symbol.bases.clone())
            .unwrap_or_default()
    }
}

fn resolves(record: &facts::Facts, path: &str) -> Option<String> {
    let mut idx = index::Index::default();
    idx.add_file("f.ts", record);
    idx.seal();
    let mut source = RecordSource(record);
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    let symbol = record.symbols.iter().find(|symbol| symbol.name.is_empty())?;
    match resolver.call_at(path, symbol, 0, 0, record, resolve::Scope::default()) {
        resolve::Outcome::Bound(bound) => Some(idx.id(&bound.row).to_string()),
        _ => None,
    }
}

fn overridden_of(record: &facts::Facts, class: &str, name: &str) -> Option<String> {
    let mut idx = index::Index::default();
    idx.add_file("f.ts", record);
    idx.seal();
    let mut source = RecordSource(record);
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    resolver.overridden(0, class, name).map(|row| idx.id(&row).to_string())
}

#[test]
fn overloads_are_one_symbol() {
    let record = extract("function f(a: string): void;\nfunction f(a: number): void;\nfunction f(a: any) {}\nf('x');\nf(1);\n");
    let rows = symbols_named(&record, "f");
    assert_eq!(rows.len(), 1, "every overload signature and the implementation are one symbol: {:?}", rows.iter().map(|row| row.line).collect::<Vec<_>>());
    assert_eq!(rows[0].line, 3, "the implementation is the symbol");
    let bound = resolves(&record, "f");
    assert!(bound.as_deref().is_some_and(|id| id.ends_with(":f")), "a call resolves to f: {bound:?}");
}

#[test]
fn interfaces_merge_and_the_class_satisfies_both() {
    let record = extract("interface A { x: number }\ninterface A { y: string }\nclass C implements A { x = 1; y = 'a'; }\n");
    assert_eq!(symbols_named(&record, "A").len(), 1, "the two interface declarations merge");
    assert!(has_member(&record, "A", "x"), "the first declaration's member");
    assert!(has_member(&record, "A", "y"), "the second declaration's member");
    assert!(symbols_named(&record, "C")[0].bases.iter().any(|base| base == "A"), "C implements A");
    assert!(has_member(&record, "C", "x") && has_member(&record, "C", "y"), "C satisfies both members");
}

#[test]
fn an_override_references_its_abstract_base() {
    let record = extract("abstract class B {\n  abstract run(): void;\n}\nclass D extends B {\n  run(): void {}\n}\n");
    assert!(has_member(&record, "B", "run"), "the abstract method is a member");
    assert!(has_member(&record, "D", "run"), "the override is a member");
    let base = overridden_of(&record, "D", "run");
    assert!(base.as_deref().is_some_and(|id| id.ends_with("B.run")), "the override names the base declaration: {base:?}");
}

#[test]
fn access_modifiers_keep_members_and_do_not_gate_references() {
    let record = extract("class M {\n  #secret = 1;\n  private hidden = 2;\n  protected half = 3;\n  public open = 4;\n  readonly fixed = 5;\n}\nconst m = new M();\nm.hidden;\n");
    for name in ["secret", "hidden", "half", "open", "fixed"] {
        assert!(has_member(&record, "M", name), "{name} stays a member");
    }
    assert_eq!(symbols_named(&record, "secret").len(), 1, "one member, one spelling");
    // No access checking: an outside read is still a reference by name.
    let calls: Vec<String> = record.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone())).collect();
    assert!(calls.iter().any(|path| path == "m.hidden" || path.ends_with(".hidden")), "the outside read references hidden: {calls:?}");
}

#[test]
fn an_overload_signature_without_an_implementation_is_not_a_value() {
    let record = extract("function g(a: string): void;\n");
    assert!(symbols_named(&record, "g").is_empty(), "no implementation, no value symbol");
    assert_eq!(resolves(&record, "g"), None, "nothing to resolve to");
}
