//! JSX/React reachability: an element name and an attribute value are references.
//!
//! `<Foo />` names the component `Foo`, `<Foo.Bar />` names the member
//! `Foo.Bar`, and `<Foo onClick={handler} />` passes `handler` as a value, so
//! the resolver must reach those declarations. A destructured prop is a binding,
//! not a reference, and a custom hook is an ordinary function call.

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
    index.add_file("jsx.jsx", record);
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
fn a_jsx_component_reference_binds() {
    let record = record(
        "function Foo() { return null; }\nFoo.Bar = function () { return 1; };\nconst a = <Foo />;\nconst b = <Foo.Bar />;\n",
    );
    let bound = bound_calls(&record);
    assert!(bound.iter().any(|(path, id, _)| path == "Foo" && id.ends_with(":Foo")), "Foo did not bind: {bound:?}");
    assert!(
        bound.iter().any(|(path, id, _)| path == "Foo.Bar" && id.ends_with(":Foo.Bar")),
        "Foo.Bar did not bind: {bound:?}"
    );
}

#[test]
fn an_attribute_value_references_its_handler() {
    let record = record(
        "function handler() { return 1; }\nfunction Foo(props) { return null; }\nconst a = <Foo onClick={handler} />;\n",
    );
    let bound = bound_calls(&record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "handler" && id.ends_with(":handler")),
        "the onClick value did not reference handler: {bound:?}"
    );
}

#[test]
fn a_destructured_prop_is_a_binding_not_a_reference() {
    let record = record("function Foo({ onClick, children }) { return null; }\n");
    for prop in ["onClick", "children"] {
        assert!(!record.symbols.iter().any(|symbol| symbol.name == prop), "a prop became a symbol: {prop}");
    }
}

#[test]
fn a_custom_hook_is_an_ordinary_call() {
    let record = record("function useFoo() { return 1; }\nconst value = useFoo();\n");
    let bound = bound_calls(&record);
    assert!(
        bound.iter().any(|(path, id, _)| path == "useFoo" && id.ends_with(":useFoo")),
        "useFoo did not resolve as a function: {bound:?}"
    );
}

#[test]
fn a_hook_dependency_array_references_its_names() {
    let record = record(
        "function a() {}\nfunction b() {}\nfunction C() {\n  useEffect(() => {}, [a, b]);\n  return useMemo(() => 1, [b]);\n}\n",
    );
    let bound = bound_calls(&record);
    for name in ["a", "b"] {
        assert!(
            bound.iter().any(|(path, id, _)| path == name && id.ends_with(&format!(":{name}"))),
            "the dependency {name} did not bind: {bound:?}"
        );
    }
}

#[test]
fn a_wrapper_component_references_what_it_wraps() {
    let record = record(
        "function Bar() { return null; }\nconst Foo = memo(Bar);\nfunction render(props, ref) { return null; }\nconst Forward = forwardRef(render);\nfunction load() { return import('./x'); }\nconst Lazy = React.lazy(load);\n",
    );
    let bound = bound_calls(&record);
    for name in ["Bar", "render", "load"] {
        assert!(
            bound.iter().any(|(path, id, _)| path == name && id.ends_with(&format!(":{name}"))),
            "the wrapped {name} did not bind: {bound:?}"
        );
    }
}
