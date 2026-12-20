//! Object-literal and prototype members resolve like class members.
//!
//! A member written as `{ m() {} }` or `X.prototype.m = function` is a
//! declaration, and a later `obj.m()` names it. The resolver binds the
//! dotted call to that member instead of leaving the definition looking
//! unused.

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
fn bound_calls_with<S: resolve::ImportSource>(
    record: &facts::Facts,
    imports: &mut S,
) -> Vec<(String, String, &'static str)> {
    let mut index = index::Index::default();
    index.add_file("member.js", record);
    index.seal();
    let mut resolver = resolve::Resolver::new(&index, imports);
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

fn bound_calls(record: &facts::Facts) -> Vec<(String, String, &'static str)> {
    bound_calls_with(record, &mut NoImports)
}

/// The bases a class row declares, so inheritance through `extends` is
/// followed the way the pack reader follows it.
struct FactsBases(Vec<(String, Vec<String>)>);

impl FactsBases {
    fn of(record: &facts::Facts) -> FactsBases {
        FactsBases(
            record
                .symbols
                .iter()
                .filter(|symbol| symbol.kind == facts::KIND_CLASS)
                .map(|symbol| (symbol.name.clone(), symbol.bases.clone()))
                .collect(),
        )
    }
}

impl resolve::ImportSource for FactsBases {
    fn imports_of(&mut self, _file: u32) -> std::rc::Rc<Vec<facts::Import>> {
        std::rc::Rc::new(Vec::new())
    }

    fn bases_of(&mut self, _file: u32, class: &str) -> Vec<String> {
        self.0.iter().find(|row| row.0 == class).map(|row| row.1.clone()).unwrap_or_default()
    }
}

#[test]
fn an_object_literal_method_invoked_later_is_bound() {
    let record = record(
        "const Stack = {\n  nextElements() { return 1; },\n};\nStack.nextElements();\n",
    );
    assert!(record.symbols.iter().any(|symbol| symbol.name == "nextElements"), "the member");
    assert!(
        bound_calls(&record)
            .iter()
            .any(|(path, id, _)| path == "Stack.nextElements" && id.ends_with(":nextElements")),
        "Stack.nextElements did not bind: {:?}",
        bound_calls(&record)
    );
}

#[test]
fn a_prototype_assignment_invoked_later_is_bound() {
    let record = record(
        "function F() {}\nF.prototype.m = function () { return 2; };\nnew F().m();\n",
    );
    assert!(record.symbols.iter().any(|symbol| symbol.key == "F.prototype.m"), "the member");
    assert!(
        bound_calls(&record)
            .iter()
            .any(|(path, id, _)| path == ".m" && id.ends_with(":F.prototype.m")),
        "new F().m did not bind: {:?}",
        bound_calls(&record)
    );
}

#[test]
fn a_member_that_is_never_read_stays_unbound() {
    let record = record(
        "const obj = {\n  read() { return 1; },\n  never: 2,\n};\nobj.read();\n",
    );
    let bound = bound_calls(&record);
    assert!(bound.iter().any(|(_, id, _)| id.ends_with(":read")), "obj.read did not bind: {bound:?}");
    assert!(!bound.iter().any(|(_, id, _)| id.contains("never")), "an unread key bound: {bound:?}");
}

#[test]
fn a_member_inherited_from_a_prototype_is_bound() {
    let record = record(
        "function Parent() {}\nParent.prototype.m = function () { return 1; };\nfunction Other() {}\nOther.prototype.m = function () { return 2; };\nfunction Child() {}\nChild.prototype = Object.create(Parent.prototype);\nconst c = new Child();\nc.m();\n",
    );
    let bound = bound_calls(&record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "c.m" && id.ends_with(":Parent.prototype.m")),
        "c.m did not reach Parent.prototype.m: {bound:?}"
    );
    assert!(
        !bound.iter().any(|(path, id, _)| path == "c.m" && id.ends_with(":Other.prototype.m")),
        "c.m bound the wrong prototype: {bound:?}"
    );
}

#[test]
fn a_member_inherited_from_a_class_base_is_bound() {
    let record = record(
        "class Parent {\n  m() { return 1; }\n}\nclass Other {\n  m() { return 2; }\n}\nclass Child extends Parent {}\nconst c = new Child();\nc.m();\n",
    );
    let mut bases = FactsBases::of(&record);
    let bound = bound_calls_with(&record, &mut bases);
    assert!(
        bound.iter().any(|(path, id, strategy)| path == "c.m" && id.ends_with(":Parent.m") && *strategy == "typed-variable"),
        "c.m did not reach Parent.m through extends: {bound:?}"
    );
    assert!(!bound.iter().any(|(_, id, _)| id.ends_with(":Other.m")), "c.m bound the wrong base: {bound:?}");
}

#[test]
fn an_enum_like_object_member_is_referenced() {
    let record = record("const Colors = { RED: 1, BLUE: 2 };\nColors.RED;\n");
    assert!(record.symbols.iter().any(|symbol| symbol.key == "Colors.RED"), "the member");
    let bound = bound_calls(&record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "Colors.RED" && id.ends_with(":Colors.RED")),
        "Colors.RED did not bind: {bound:?}"
    );
    assert!(!bound.iter().any(|(_, id, _)| id.ends_with(":Colors.BLUE")), "an unread member bound: {bound:?}");
}

#[test]
fn super_method_follows_the_base() {
    let record = record(
        "class Parent {\n  m() { return 1; }\n}\nclass Child extends Parent {\n  n() { return super.m(); }\n}\n",
    );
    let mut bases = FactsBases::of(&record);
    let bound = bound_calls_with(&record, &mut bases);
    assert!(
        bound.iter().any(|(path, id, strategy)| path == "super.m" && id.ends_with(":Parent.m") && *strategy == "super"),
        "super.m did not reach Parent.m: {bound:?}"
    );
}

#[test]
fn static_members_and_this_constructor_bind() {
    let static_record = record("class Child {\n  static sm() { return 1; }\n}\nChild.sm();\n");
    let bound = bound_calls(&static_record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "Child.sm" && id.ends_with(":Child.sm")),
        "Child.sm did not bind: {bound:?}"
    );

    let class_record = record("class A {\n  m() { return this.constructor.name; }\n}\n");
    let bound = bound_calls(&class_record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "self.constructor" && id.ends_with(":A")),
        "this.constructor did not bind to A: {bound:?}"
    );
}

#[test]
fn accessors_are_members_and_a_read_binds() {
    let record = record(
        "class A {\n  get x() { return 1; }\n  set x(v) { this.v = v; }\n}\nconst a = new A();\na.x;\n",
    );
    assert!(record.symbols.iter().any(|symbol| symbol.key == "A.x"), "the getter");
    assert!(record.symbols.iter().any(|symbol| symbol.key.starts_with("A.x@")), "the setter");
    let bound = bound_calls(&record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "a.x" && id.contains(":A.x")),
        "a.x did not bind to an accessor: {bound:?}"
    );
}

#[test]
fn an_overridden_method_binds_the_child() {
    let record = record(
        "class Parent {\n  m() { return 1; }\n}\nclass Child extends Parent {\n  m() { return 2; }\n}\nconst c = new Child();\nc.m();\n",
    );
    let mut bases = FactsBases::of(&record);
    let bound = bound_calls_with(&record, &mut bases);
    assert!(
        bound.iter().any(|(path, id, _)| path == "c.m" && id.ends_with(":Child.m")),
        "c.m did not bind Child.m: {bound:?}"
    );
    assert!(!bound.iter().any(|(path, id, _)| path == "c.m" && id.ends_with(":Parent.m")), "c.m bound the parent: {bound:?}");
}

#[test]
fn a_private_member_is_declared_and_bound() {
    let record = record("class A {\n  #n = 0;\n  m() { return this.#n; }\n}\n");
    assert!(
        record.symbols.iter().any(|symbol| symbol.owner == "A" && symbol.name == "n"),
        "the private member was not declared"
    );
    let bound = bound_calls(&record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "self.n" && id.ends_with(":A.n")),
        "this.#n did not bind to A.n: {bound:?}"
    );
}
