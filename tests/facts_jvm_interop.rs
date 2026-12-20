//! JVM cross-language and zero-paren references: a Scala selection without an
//! argument list, a Scala call into a Java type in another file, and a
//! companion `apply` that lives beside its class in another file.
//!
//! The fact is a call path; the resolver decides whether a declaration exists.
//! A field access on a value receiver is pinned as *not* a call fact: the
//! scanner only reads a lower-case member on a class/object-like head.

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

fn calls_of(record: &facts::Facts, name: &str) -> Vec<String> {
    record
        .symbols
        .iter()
        .filter(|symbol| symbol.name == name)
        .flat_map(|symbol| symbol.calls.iter().map(|call| call.path.clone()))
        .collect()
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

fn resolve_records(records: &[(&str, &facts::Facts)], file: u32, caller: &str, path: &str) -> Option<String> {
    let mut idx = index::Index::default();
    for (name, record) in records {
        idx.add_file(name, record);
    }
    idx.seal();
    let record = records[file as usize].1;
    let symbol = record.symbols.iter().find(|symbol| symbol.name == caller)?;
    let position = symbol.calls.iter().position(|call| call.path == path)?;
    let mut source = NoImports;
    let mut resolver = resolve::Resolver::new(&idx, &mut source);
    match resolver.call_at(path, symbol, position, file, record, resolve::Scope::default()) {
        resolve::Outcome::Bound(bound) => Some(idx.id(&bound.row).to_string()),
        _ => None,
    }
}

const ZERO_PAREN: &str = "class Box {\n  def size: Int = 1\n}\nobject Main {\n  val b = new Box\n  def run: Int = b.size\n}\n";

#[test]
fn a_zero_paren_selection_is_a_call_to_the_declared_method() {
    let record = extract(ZERO_PAREN, Lang::Scala);
    let calls = calls_of(&record, "run");
    assert!(calls.iter().any(|call| call == "b.size"), "b.size is missing: {calls:?}");
    assert_eq!(resolve_records(&[("zero.scala", &record)], 0, "run", "b.size").as_deref(), Some("zero.scala:Box.size"));
}

#[test]
fn a_field_access_on_a_value_receiver_is_not_a_call_fact() {
    let source = "class Holder {\n  val name: String = \"x\"\n}\nobject M {\n  val h = new Holder\n  def f: String = h.name\n}\n";
    let record = extract(source, Lang::Scala);
    let calls = calls_of(&record, "f");
    assert!(!calls.iter().any(|call| call == "h.name"), "h.name was recorded as a call: {calls:?}");
    assert_eq!(resolve_records(&[("field.scala", &record)], 0, "f", "h.name"), None);
}

#[test]
fn a_scala_call_into_a_java_type_in_another_file_resolves() {
    let java = "package demo;\npublic class Util {\n  public static int twice(int x) { return x * 2; }\n}\n";
    let scala = "import demo.Util\nobject S {\n  def go: Int = Util.twice(2)\n}\n";
    let java_facts = extract(java, Lang::Java);
    let scala_facts = extract(scala, Lang::Scala);
    let calls = calls_of(&scala_facts, "go");
    assert!(calls.iter().any(|call| call == "Util.twice"), "Util.twice is missing: {calls:?}");
    let records = [("demo/Util.java", &java_facts), ("use.scala", &scala_facts)];
    assert_eq!(resolve_records(&records, 1, "go", "Util.twice").as_deref(), Some("demo/Util.java:Util.twice"));
}

#[test]
fn a_companion_apply_in_another_file_resolves() {
    let companion = "class Foo\nobject Foo {\n  def apply(): Foo = new Foo\n}\n";
    let user = "object Use {\n  def make: Foo = Foo.apply()\n}\n";
    let a = extract(companion, Lang::Scala);
    let b = extract(user, Lang::Scala);
    let calls = calls_of(&b, "make");
    assert!(calls.iter().any(|call| call == "Foo.apply"), "Foo.apply is missing: {calls:?}");
    let records = [("foo.scala", &a), ("use.scala", &b)];
    assert_eq!(resolve_records(&records, 1, "make", "Foo.apply").as_deref(), Some("foo.scala:Foo.apply"));
}

#[test]
fn an_undeclared_zero_paren_member_stays_unresolved() {
    let source = "class Box\nobject M {\n  val b = new Box\n  def f = b.missing\n}\n";
    let record = extract(source, Lang::Scala);
    let calls = calls_of(&record, "f");
    // Nothing declares `missing`, so no call fact is invented for it: an
    // unknown member is not a call, and there is nothing to resolve.
    assert!(!calls.iter().any(|call| call == "b.missing"), "b.missing became a call fact: {calls:?}");
    assert_eq!(resolve_records(&[("missing.scala", &record)], 0, "f", "b.missing"), None);
}
