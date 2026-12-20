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
fn bound_calls(record: &facts::Facts) -> Vec<(String, String, &'static str)> {
    let mut index = index::Index::default();
    index.add_file("member.js", record);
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
