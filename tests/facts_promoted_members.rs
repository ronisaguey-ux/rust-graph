//! A promoted member is reached through its embedding type or mixin.
//!
//! `type S struct { Base }` makes Base a base of S, so `s.M()` and `s.Field`
//! find Base's members when S does not declare them. A method S does declare
//! wins. Python's class list is the same walk: `class C(A, B)` reaches B.m.
//! A Rust `Deref` target is not followed: it needs the field's type.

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

fn bases_of(record: &facts::Facts, name: &str) -> Vec<String> {
    record
        .symbols
        .iter()
        .find(|symbol| symbol.name == name && symbol.kind == facts::KIND_CLASS)
        .map(|symbol| symbol.bases.clone())
        .unwrap_or_default()
}

fn resolve_in(record: &facts::Facts, file: &str, caller: &str, path: &str) -> Option<String> {
    struct RecordSource<'a>(&'a facts::Facts);
    impl resolve::ImportSource for RecordSource<'_> {
        fn imports_of(&mut self, _file: u32) -> std::rc::Rc<Vec<facts::Import>> {
            std::rc::Rc::new(Vec::new())
        }
        fn bases_of(&mut self, _file: u32, class: &str) -> Vec<String> {
            self.0
                .symbols
                .iter()
                .find(|symbol| symbol.name == class && symbol.kind == facts::KIND_CLASS)
                .map(|symbol| symbol.bases.clone())
                .unwrap_or_default()
        }
    }

    let mut idx = index::Index::default();
    idx.add_file(file, record);
    idx.seal();
    let symbol = record.symbols.iter().find(|symbol| symbol.name == caller)?;
    let mut source = RecordSource(record);
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    match resolver.call_at(path, symbol, 0, 0, record, resolve::Scope::default()) {
        resolve::Outcome::Bound(bound) => Some(idx.id(&bound.row).to_string()),
        _ => None,
    }
}

const GO: &str = "package p\ntype Base struct {\n\tField int\n}\nfunc (b Base) M() {}\ntype S struct {\n\tBase\n}\nfunc (s S) M() {}\ntype P struct {\n\t*Base\n}\nfunc f(s S) {\n\ts.M()\n\t_ = s.Field\n}\nfunc g(p P) {\n\tp.M()\n}\n";
const PYTHON: &str = "class A:\n    def a(self):\n        pass\n\nclass B:\n    def m(self):\n        pass\n\nclass D(B):\n    def m(self):\n        pass\n\nclass C(A, D):\n    def run(self):\n        self.m()\n\nclass C2(A, B):\n    def run2(self):\n        self.m()\n";

#[test]
fn a_go_embedded_type_is_a_base() {
    let record = extract(GO, Lang::Go);
    assert_eq!(bases_of(&record, "S"), ["Base"]);
    assert_eq!(bases_of(&record, "P"), ["Base"], "a pointer embedding is a base too");
}

#[test]
fn a_go_promoted_method_and_field_resolve_through_the_base() {
    let record = extract(GO, Lang::Go);
    assert_eq!(resolve_in(&record, "fixture.go", "g", "p.M").as_deref(), Some("fixture.go:Base.M"));
    assert_eq!(resolve_in(&record, "fixture.go", "f", "Field").as_deref(), Some("fixture.go:Base.Field"));
}

#[test]
fn a_go_override_wins_over_the_promoted_method() {
    let record = extract(GO, Lang::Go);
    assert_eq!(resolve_in(&record, "fixture.go", "f", "s.M").as_deref(), Some("fixture.go:S.M"));
    assert_ne!(resolve_in(&record, "fixture.go", "f", "s.M").as_deref(), Some("fixture.go:Base.M"));
}

#[test]
fn a_python_mixin_method_is_reached_through_the_base_list() {
    let record = extract(PYTHON, Lang::Python);
    assert_eq!(bases_of(&record, "C"), ["A", "D"]);
    assert_eq!(resolve_in(&record, "fixture.py", "run", "self.m").as_deref(), Some("fixture.py:D.m"));
}

#[test]
fn a_python_mixin_without_an_override_reaches_the_second_base() {
    let record = extract(PYTHON, Lang::Python);
    assert_eq!(bases_of(&record, "C2"), ["A", "B"]);
    // The nearest declaration wins: D.m is ahead of B.m in C(A, D), while
    // C2(A, B) reaches B.m itself.
    assert_eq!(resolve_in(&record, "fixture.py", "run2", "self.m").as_deref(), Some("fixture.py:B.m"));
}
