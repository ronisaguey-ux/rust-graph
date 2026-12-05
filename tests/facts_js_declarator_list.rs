//! A `var`/`let`/`const` list goes on after a declarator's function body.
//!
//! corpus45-large local_script_rules.js: `const E = () => { … }, x = 1,
//! N = e => { … }, W = (t, n = new WeakMap) => { … };`. The `}` ended the
//! declarator list, so `x = 1, N = e =>` was read as one statement, every
//! later arrow in the list lost its name, and `W`'s parameter default was
//! filed as a call of the enclosing symbol the CST never writes.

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

#[test]
fn a_declarator_list_goes_on_after_a_function_body() {
    let source = "function f() {\n  const E = () => {\n    c();\n  }, x = 1, N = e => {\n    a();\n  }, W = (t, n = new WeakMap) => {\n    b();\n  };\n}\n";
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    for name in ["E", "N", "W"] {
        assert!(lexer.symbols.iter().any(|symbol| symbol.name == name), "the lexer lost the name {name}");
    }
    for symbol in &lexer.symbols {
        assert!(symbol.calls.iter().all(|call| call.path != "WeakMap"), "a parameter default was filed as a call");
    }
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}

#[test]
fn a_function_body_starts_outside_the_declarator_list() {
    // `this.type = e, this.x = t` is one statement with the comma operator:
    // the list the function is a value in does not reach into its body.
    for head in ["const a = g(o), d = function (e, t) {", "const a = 1, d = (e, t) => {"] {
        let source = format!("function f(o) {{\n  {head}\n    this.type = e, this.x = t;\n  }};\n}}\n");
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{head}: {}", verdict.detail());
    }
}

#[test]
fn a_declarator_list_goes_on_after_a_callback_body() {
    // The `}` of a callback inside a declarator's value ended nothing: the
    // statement went on, but the list did not, so `q` lost its name.
    for value in ["n.some((t => {\n  }))", "g(function () {\n  })", "g(() => {\n    a();\n  }), y = 2"] {
        let source = format!("function f() {{\n  const x = 1, v = {value}, q = (t, n = new WeakMap) => {{\n  }};\n}}\n");
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        assert!(lexer.symbols.iter().any(|symbol| symbol.name == "q"), "{value}: the lexer lost the name q");
        for symbol in &lexer.symbols {
            assert!(symbol.calls.iter().all(|call| call.path != "WeakMap"), "{value}: a parameter default was filed as a call");
        }
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{value}: {}", verdict.detail());
    }
}

#[test]
fn a_keyword_spelled_binder_is_a_declarator_name() {
    // d3: `var document = this.ownerDocument, namespace = this.namespaceURI;`.
    // `namespace` and `interface` lex as keywords in the CST, which bound
    // nothing for them, so the lexer's event looked lost.
    for name in ["namespace", "interface"] {
        let source = format!("function create() {{\n  var document = this.ownerDocument, {name} = this.namespaceURI;\n  return {name};\n}}\n");
        let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
        let lexer = parser::parse(source.as_bytes(), language);
        let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("a JavaScript tree");
        let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
        let verdict = pipeline::loses_in(&lexer, &deep, &source);
        assert!(!verdict.lost(), "{name}: {}", verdict.detail());
    }
}
