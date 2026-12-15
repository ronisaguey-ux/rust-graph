//! PHP statements whose head the one-pass lexer misread.
//!
//! - `$use = ltrim(...)` assigns a variable: the lexer drops the `$`, and the
//!   name matched the import word `use`, so every string in the statement was
//!   filed as a module (laravel View/Compilers/Concerns/CompilesUseStatements.php:17).
//! - `f(function ($u) use ($c) {`: a closure with captures is a function of its
//!   own, as one without them is; the `use (…)` group before the brace hid the
//!   `function` word and the body folded into the call's value
//!   (laravel Database/Concerns/BuildsQueries.php:425).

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

fn records(source: &str) -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("php", source.as_bytes()).expect("a PHP row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Php).expect("a PHP tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Php);
    (lexer, deep)
}

#[test]
fn a_variable_named_like_an_import_word_imports_nothing() {
    let source = "<?php\nfunction compileUse($expression)\n{\n    $use = ltrim(trim($expression, \" '\\\"\"), '\\\\');\n    $require = 'x.php';\n    return \"<?php use \\\\{$use}; ?>\";\n}\n";
    let (lexer, deep) = records(source);
    assert!(lexer.imports.is_empty(), "{:?}", lexer.imports.iter().map(|row| &row.module).collect::<Vec<_>>());
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
}

#[test]
fn yield_from_is_not_a_call_to_from() {
    let source = "<?php\nfunction f($item, $depth)\n{\n    yield from $item;\n    yield from (new static($item))->flatten($depth - 1);\n}\n";
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    let calls: Vec<&facts::Call> = lexer.symbols.iter().flat_map(|symbol| symbol.calls.iter()).collect();
    assert!(
        calls.iter().all(|row| row.path != "from"),
        "{:?}",
        calls.iter().map(|row| &row.path).collect::<Vec<_>>()
    );
}

#[test]
fn a_closure_with_captures_is_its_own_symbol() {
    let source = "<?php\nclass A\n{\n    public function m($b, $c)\n    {\n        $f = function ($b) use ($c) {\n            $b->each(function ($u) use ($c) {\n                $u->where($c);\n            });\n        };\n    }\n}\n";
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    let closure = lexer.symbols.iter().find(|row| row.name == "<anonymous>@7").expect("the capturing closure's symbol");
    assert!(closure.events.contains("[\"x\",8,"), "{}", closure.events);
    assert!(deep.symbols.iter().any(|row| row.name == "<anonymous>@7"), "the CST's closure symbol");
}
