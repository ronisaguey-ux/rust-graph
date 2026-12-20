//! A constant or static field is a member of its type, and its path binds.
//!
//! The readers walked `const N`, a Go const block and a class attribute as
//! statements, so no row carried the name: `Type::N`, `Type.FIELD`,
//! `Class.ATTR` and `self.ATTR` had nothing to bind to and the constant looked
//! unused. The member row and the reference are pinned here per language.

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

fn calls_of(record: &facts::Facts, name: &str) -> Vec<String> {
    record
        .symbols
        .iter()
        .filter(|symbol| symbol.name == name)
        .flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone()))
        .collect()
}

fn resolve_records(
    records: &[(&str, &facts::Facts)],
    file: u32,
    caller: &str,
    path: &str,
    scope: resolve::Scope,
) -> Option<String> {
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
    for (name, record) in records {
        idx.add_file(name, record);
    }
    idx.seal();
    let record = records[file as usize].1;
    let symbol = record.symbols.iter().find(|symbol| symbol.name == caller)?;
    let mut source = NoImports;
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    match resolver.call_at(path, symbol, 0, 0, record, scope) {
        resolve::Outcome::Bound(bound) => Some(idx.id(&bound.row).to_string()),
        _ => None,
    }
}

fn resolve_in(record: &facts::Facts, file: &str, caller: &str, path: &str) -> Option<String> {
    resolve_records(&[(file, record)], 0, caller, path, resolve::Scope::default())
}

const RUST: &str = "struct Type;\nimpl Type {\n    const N: u32 = 1;\n}\nfn f() {\n    let x = Type::N;\n}\n";
const GO: &str = "package p\nconst (\n\tA = iota\n\tB\n)\nconst C int = 2\nfunc f() {\n\t_ = A\n\t_ = C\n}\n";
const JAVA: &str = "class Type {\n    static final int FIELD = 1;\n}\nclass Use {\n    void f() {\n        int x = Type.FIELD;\n    }\n}\n";
const KOTLIN: &str = "object Type {\n    const val FIELD = 1\n}\nfun f() {\n    val local = 0\n    val x = Type.FIELD\n}\n";
const PYTHON: &str = "class Type:\n    ATTR = 1\n    def f(self):\n        return self.ATTR\n\ndef g():\n    return Type.ATTR\n";
const CSHARP: &str = "class Type {\n    public const int N = 1;\n    public static readonly int M = 2;\n}\nclass Use {\n    void F() {\n        int x = Type.N;\n        int y = Type.M;\n    }\n}\n";

#[test]
fn a_rust_associated_const_is_a_member_and_its_path_binds() {
    let record = extract(RUST, Lang::Rust);
    assert!(has_member(&record, "Type", "N"), "Type.N is missing");
    let calls = calls_of(&record, "f");
    assert!(calls.iter().any(|call| call == "Type.N"), "the path reference is missing: {calls:?}");
    assert_eq!(resolve_in(&record, "fixture.rs", "f", "Type.N").as_deref(), Some("fixture.rs:Type.N"));
    assert_eq!(resolve_in(&record, "fixture.rs", "f", "N").as_deref(), Some("fixture.rs:Type.N"));
}

#[test]
fn a_go_const_block_declares_every_name() {
    let record = extract(GO, Lang::Go);
    for name in ["A", "B", "C"] {
        assert!(record.symbols.iter().any(|symbol| symbol.owner.is_empty() && symbol.name == name), "{name} is missing");
    }
    let calls = calls_of(&record, "f");
    assert!(calls.iter().any(|call| call == "A"), "the reference to A is missing: {calls:?}");
    assert_eq!(resolve_in(&record, "fixture.go", "f", "A").as_deref(), Some("fixture.go:A"));
    assert_eq!(resolve_in(&record, "fixture.go", "f", "C").as_deref(), Some("fixture.go:C"));
}

#[test]
fn a_java_static_field_is_a_member_and_its_name_binds() {
    let record = extract(JAVA, Lang::Java);
    assert!(has_member(&record, "Type", "FIELD"), "Type.FIELD is missing");
    assert_eq!(resolve_in(&record, "fixture.java", "f", "FIELD").as_deref(), Some("fixture.java:Type.FIELD"));
    assert_eq!(resolve_in(&record, "fixture.java", "f", "Type.FIELD").as_deref(), Some("fixture.java:Type.FIELD"));
}

#[test]
fn a_kotlin_const_is_a_member_and_a_local_is_not() {
    let record = extract(KOTLIN, Lang::Kotlin);
    assert!(has_member(&record, "Type", "FIELD"), "Type.FIELD is missing");
    assert!(!has_member(&record, "Type", "local"), "a local val became a member");
    assert_eq!(resolve_in(&record, "fixture.kt", "f", "Type.FIELD").as_deref(), Some("fixture.kt:Type.FIELD"));
    assert_eq!(resolve_in(&record, "fixture.kt", "f", "FIELD").as_deref(), Some("fixture.kt:Type.FIELD"));
}

#[test]
fn a_python_class_attribute_is_a_member_and_self_names_it() {
    let record = extract(PYTHON, Lang::Python);
    assert!(has_member(&record, "Type", "ATTR"), "Type.ATTR is missing");
    assert_eq!(resolve_in(&record, "fixture.py", "g", "Type.ATTR").as_deref(), Some("fixture.py:Type.ATTR"));
    assert_eq!(resolve_in(&record, "fixture.py", "f", "self.ATTR").as_deref(), Some("fixture.py:Type.ATTR"));
}

#[test]
fn a_csharp_const_or_readonly_field_is_a_member() {
    let record = extract(CSHARP, Lang::CSharp);
    assert!(has_member(&record, "Type", "N"), "Type.N is missing");
    assert!(has_member(&record, "Type", "M"), "Type.M is missing");
    assert_eq!(resolve_in(&record, "fixture.cs", "F", "Type.N").as_deref(), Some("fixture.cs:Type.N"));
    assert_eq!(resolve_in(&record, "fixture.cs", "F", "M").as_deref(), Some("fixture.cs:Type.M"));
}

const GO_EDGE: &str = "package p\nconst (\n\tA = 1 << iota\n\tB\n)\nconst (\n\tX = 1\n\tY\n)\nfunc f() {\n\t_ = A\n\t_ = B\n\t_ = X\n\t_ = Y\n}\n";
const GO_FILE_A: &str = "package p\nconst Exported = 1\n";
const GO_FILE_B: &str = "package p\nfunc f() int {\n\tx := Exported\n\treturn x\n}\n";
const RUST_TRAIT: &str = "trait T {\n    const N: u32;\n}\nstruct S;\nimpl T for S {\n    const N: u32 = 1;\n}\nfn f<U: T>() {\n    let x = U::N;\n}\nfn g() {\n    let y = S::N;\n}\n";
const PYTHON_ENUM: &str = "from enum import IntEnum, auto\nclass E(IntEnum):\n    A = auto()\n    B = auto()\n    UNUSED = 3\ndef f(x: E):\n    return x == E.A\n";

#[test]
fn a_go_shift_and_implicit_repetition_declare_every_name() {
    let record = extract(GO_EDGE, Lang::Go);
    for name in ["A", "B", "X", "Y"] {
        assert!(record.symbols.iter().any(|symbol| symbol.owner.is_empty() && symbol.name == name), "{name} is missing");
    }
    let calls = calls_of(&record, "f");
    for name in ["A", "B", "X", "Y"] {
        assert!(calls.iter().any(|call| call == name), "the reference to {name} is missing: {calls:?}");
    }
}

#[test]
fn a_go_constant_reference_reaches_another_file_of_the_package() {
    let a = extract(GO_FILE_A, Lang::Go);
    let b = extract(GO_FILE_B, Lang::Go);
    assert!(calls_of(&b, "f").iter().any(|call| call == "Exported"), "the cross-file reference is missing");
    let scope = resolve::Scope { globals: true, members: false };
    let records = [("a.go", &a), ("b.go", &b)];
    assert_eq!(resolve_records(&records, 1, "f", "Exported", scope).as_deref(), Some("a.go:Exported"));
}

#[test]
fn a_rust_trait_const_binds_through_a_generic_bound() {
    let record = extract(RUST_TRAIT, Lang::Rust);
    assert!(has_member(&record, "T", "N"), "T.N is missing");
    assert!(has_member(&record, "S", "N"), "S.N is missing");
    let calls = calls_of(&record, "f");
    assert!(calls.iter().any(|call| call == "U.N"), "the bounded path is missing: {calls:?}");
    assert_eq!(resolve_in(&record, "fixture.rs", "f", "U.N").as_deref(), Some("fixture.rs:T.N"));
    assert_eq!(resolve_in(&record, "fixture.rs", "g", "S.N").as_deref(), Some("fixture.rs:S.N"));
}

#[test]
fn a_python_intenum_member_binds_and_an_unreferenced_one_stays_unreferenced() {
    let record = extract(PYTHON_ENUM, Lang::Python);
    for name in ["A", "B", "UNUSED"] {
        assert!(has_member(&record, "E", name), "E.{name} is missing");
    }
    assert_eq!(resolve_in(&record, "fixture.py", "f", "E.A").as_deref(), Some("fixture.py:E.A"));
    // No over-suppression: nothing in the file names the unused member.
    assert!(
        !record.symbols.iter().flat_map(|symbol| &symbol.calls).any(|call| call.path == "UNUSED"),
        "UNUSED gained a reference it does not have"
    );
}
