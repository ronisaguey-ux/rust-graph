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

#[test]
fn prototype_and_instance_method_values_are_referenced() {
    let record = record(
        "class A {\n  m() { return 1; }\n}\nconst f = A.prototype.m;\nconst g = new A().m;\n",
    );
    let bound = bound_calls(&record);
    assert!(bound.iter().any(|(path, id, _)| path == "A.prototype.m" && id.ends_with(":A.m")), "{bound:?}");
    // The instance value spells the member without its receiver; the method
    // is reached twice, once from each read.
    assert!(bound.iter().filter(|(_, id, _)| id.ends_with(":A.m")).count() >= 2, "{bound:?}");
}

#[test]
fn object_literal_methods_are_referenced() {
    let record = record("const o = { m() {}, n: function () {} };\no.m();\no.n();\n");
    let bound = bound_calls(&record);
    for name in ["m", "n"] {
        assert!(
            bound
                .iter()
                .any(|(path, id, _)| path == &format!("o.{name}") && (id.ends_with(&format!(":{name}")) || id.ends_with(&format!(".{name}")))),
            "{name}: {bound:?}"
        );
    }
}

#[test]
fn a_getter_on_a_known_object_is_referenced() {
    let record = record("class A {\n  get x() { return 1; }\n}\nconst o = new A();\nconst v = o.x;\n");
    assert!(bound_calls(&record).iter().any(|(path, id, _)| path == "o.x" && id.ends_with(":A.x")), "{:?}", bound_calls(&record));
}

#[test]
fn a_named_export_references_its_value() {
    let record = record("function handler() {}\nexport { handler };\n");
    assert!(record.exports.iter().any(|(name, _)| name == "handler"), "the export table: {:?}", record.exports);
}

#[test]
fn missing_inline_data_and_string_members_stay_unreferenced() {
    let missing = record("const o = {};\no.missing();\n");
    assert!(!bound_calls(&missing).iter().any(|(_, id, _)| id.ends_with(":missing")), "{:?}", bound_calls(&missing));

    let inline = record("const read = ({ m: 1 }).m;\n");
    assert!(!bound_calls(&inline).iter().any(|(path, _, _)| path == "m"), "{:?}", bound_calls(&inline));

    let string = record("function m() {}\nconst text = 'm()';\n");
    assert!(!bound_calls(&string).iter().any(|(path, _, _)| path == "m"), "{:?}", bound_calls(&string));
}

#[test]
fn private_static_optional_and_tagged_shapes_are_referenced() {
    let private = record("class A {\n  #x = 1;\n  m() { return this.#x; }\n}\n");
    assert!(private.symbols.iter().any(|symbol| symbol.owner == "A" && symbol.name == "x"), "the private field");
    assert!(bound_calls(&private).iter().any(|(path, id, _)| path == "self.x" && id.ends_with(":A.x")), "{:?}", bound_calls(&private));

    let statics = record("class A {\n  static m() { return 1; }\n  static { this.m(); }\n}\n");
    assert!(bound_calls(&statics).iter().any(|(path, id, _)| path == "self.m" && id.ends_with(":A.m")), "{:?}", bound_calls(&statics));

    let optional = record("function run() {}\nrun?.();\n");
    assert!(bound_calls(&optional).iter().any(|(path, id, _)| path == "run" && id.ends_with(":run")), "{:?}", bound_calls(&optional));

    let nullish = record("class A {\n  x() { return 1; }\n}\nconst o = new A();\no.x ??= other;\n");
    assert!(bound_calls(&nullish).iter().any(|(path, id, _)| path == "o.x" && id.ends_with(":A.x")), "{:?}", bound_calls(&nullish));

    let tagged = record("function tag() {}\ntag`x`;\n");
    assert!(bound_calls(&tagged).iter().any(|(path, id, _)| path == "tag" && id.ends_with(":tag")), "{:?}", bound_calls(&tagged));
}

#[test]
fn missing_private_outside_and_string_shapes_stay_unreferenced() {
    let missing = record("class A {}\nconst o = new A();\no?.missing;\n");
    assert!(!bound_calls(&missing).iter().any(|(_, id, _)| id.ends_with(":missing")), "{:?}", bound_calls(&missing));

    let outside = record("class A {\n  #x = 1;\n}\nconst o = new A();\no.#x;\n");
    assert!(!bound_calls(&outside).iter().any(|(path, _, _)| path.contains("#x")), "{:?}", bound_calls(&outside));

    let string = record("function a() {}\nconst text = \"a?.b\";\n");
    assert!(!bound_calls(&string).iter().any(|(path, _, _)| path == "a.b"), "{:?}", bound_calls(&string));
}

#[test]
fn async_and_generator_flow_reference_their_calls() {
    let record = record(
        "async function f() {}\nfunction gen() {}\nfunction other() {}\nfunction stream() {}\nfunction ok() {}\nfunction* g() {\n  yield gen();\n  yield* other();\n}\nasync function load() {\n  await f();\n  for await (const x of stream()) {}\n  f().then(ok);\n}\n",
    );
    for name in ["f", "gen", "other", "stream", "ok"] {
        assert!(
            bound_calls(&record).iter().any(|(path, id, _)| path == name && id.ends_with(&format!(":{name}"))),
            "{name} was not referenced: {:?}",
            bound_calls(&record)
        );
    }
}

#[test]
fn event_wiring_references_its_handler() {
    let record = record(
        "function handler() {}\nemitter.on('x', handler);\nemitter.once('x', handler);\nel.addEventListener('x', handler);\n",
    );
    assert!(
        bound_calls(&record).iter().filter(|(path, id, _)| path == "handler" && id.ends_with(":handler")).count() >= 3,
        "{:?}",
        bound_calls(&record)
    );
}

#[test]
fn promise_executor_parameters_are_not_project_functions() {
    let record = record("new Promise((res, rej) => { res(1); rej(2); });\n");
    let bound = bound_calls(&record);
    assert!(!bound.iter().any(|(_, id, _)| id.ends_with(":res") || id.ends_with(":rej")), "{bound:?}");
}

#[test]
fn non_name_async_values_stay_unreferenced() {
    let record = record("async function n() { await 1; }\nfunction* s() { yield \"handler\"; }\nemitter.on('x', unknownFn);\n");
    let bound = bound_calls(&record);
    assert!(!bound.iter().any(|(path, _, _)| path == "handler"), "{bound:?}");
    assert!(!bound.iter().any(|(path, _, _)| path == "unknownFn"), "{bound:?}");
}
