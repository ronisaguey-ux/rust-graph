//! A function used as a value is a reference, not a call it never makes.
//!
//! `addEventListener('click', handler)`, `setTimeout(run, 100)`,
//! `then(ok, fail)`, `map(transform)`, `{ onClick: handler }` and `[a, b]`
//! all read the name in value position. A property key, a string and a
//! parameter that shadows the function are not references.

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
    index.add_file("values.js", record);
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

fn is_bound(record: &facts::Facts, name: &str) -> bool {
    bound_calls(record)
        .iter()
        .any(|(path, id, _)| path == name && id.ends_with(&format!(":{name}")))
}

#[test]
fn call_arguments_are_value_references() {
    let record = record(
        "function handler() {}\nfunction run() {}\nfunction ok() {}\nfunction fail() {}\nfunction transform() {}\nel.addEventListener('click', handler);\nsetTimeout(run, 100);\npromise.then(ok, fail);\narr.map(transform);\n",
    );
    for name in ["handler", "run", "ok", "fail", "transform"] {
        assert!(is_bound(&record, name), "{name} was not referenced: {:?}", bound_calls(&record));
    }
}

#[test]
fn object_and_array_values_are_references() {
    let record = record(
        "function handler() {}\nfunction a() {}\nfunction b() {}\nconst props = { onClick: handler };\nconst list = [a, b];\n",
    );
    for name in ["handler", "a", "b"] {
        assert!(is_bound(&record, name), "{name} was not referenced: {:?}", bound_calls(&record));
    }
}

#[test]
fn a_conditional_and_an_export_default_are_references() {
    let record = record(
        "function cond() {}\nfunction a() {}\nfunction b() {}\nconst pick = cond ? a : b;\nexport default a;\n",
    );
    let bound = bound_calls(&record);
    for name in ["cond", "a", "b"] {
        assert!(bound.iter().any(|(path, _, _)| path == name), "{name} was not referenced: {bound:?}");
    }
    assert!(record.exports.iter().any(|(name, _)| name == "a"), "the default export does not name a: {:?}", record.exports);
}

#[test]
fn keys_strings_and_shadowed_names_are_not_references() {
    let record = record(
        "function handler() {}\nconst table = { handler: 1 };\nconst text = 'handler';\nfunction use(handler) { return handler; }\n",
    );
    let bound = bound_calls(&record);
    assert!(!bound.iter().any(|(path, _, _)| path == "handler"), "a key, a string or a shadow bound: {bound:?}");
}
