//! A PHP closure assigned to a name, and the literals inside it.
//!
//! laravel Queue/Worker.php:383:
//! `$popJobCallback = function ($queue, $index = 0) use ($connection) {`.
//! The one-pass lexer opens a symbol named after the target and files the
//! body's `return $connection->pop(...)` there, while the CST had no
//! definition for a closure and wrote the return on the enclosing method, so
//! the symbol's one event had no counterpart and the file fell back.
//!
//! Once the body is the closure's own, its statements are compared one by one:
//! laravel Testing/LazilyRefreshDatabase.php:30 writes
//! `$this->mockConsoleOutput = false;`, a name to the lexer and a keyword leaf
//! the CST formed as the constant 0.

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
fn an_assigned_closure_is_its_own_symbol() {
    for source in [
        "<?php\nclass W\n{\n    public function next($connection)\n    {\n        $popJobCallback = function ($queue, $index = 0) use ($connection) {\n            return $connection->pop($queue, $index);\n        };\n        return $popJobCallback;\n    }\n}\n",
        // A property or static target names the closure after its last segment.
        "<?php\nclass D\n{\n    public function m($xs)\n    {\n        $this->reconnector = function ($c) {\n            return $c->pop($xs);\n        };\n        self::$q = function ($i) {\n            return $i->k();\n        };\n    }\n}\n",
        // At file level, and beside closures that stay anonymous.
        "<?php\n$top = function ($j) {\n    return $j->k();\n};\n$ys = array_map(function ($y) {\n    return strlen($y);\n}, $xs);\n$arr['k'] = function ($g) {\n    return $g->k();\n};\n",
    ] {
        let (lexer, deep) = records(source);
        let verdict = pipeline::loses_in(&lexer, &deep, source);
        assert!(!verdict.lost(), "{source}: {}", verdict.detail());
    }
}

#[test]
fn the_closure_takes_the_return_from_the_method() {
    let source = "<?php\nclass W\n{\n    public function next($connection)\n    {\n        $popJobCallback = function ($queue) use ($connection) {\n            return $connection->pop($queue);\n        };\n        return $popJobCallback;\n    }\n}\n";
    let (_, deep) = records(source);
    let closure = deep.symbols.iter().find(|row| row.name == "popJobCallback").expect("the closure's symbol");
    assert!(closure.events.contains("[\"r\",7,[\"c\""), "{}", closure.events);
    let method = deep.symbols.iter().find(|row| row.name == "next").expect("the method");
    assert!(!method.events.contains("[\"r\",7,[\"c\""), "{}", method.events);
}

#[test]
fn a_boolean_or_null_literal_is_a_name() {
    let source = "<?php\n$cb = function () {\n    $a = false;\n    $b = null;\n    $this->x = true;\n    f(false, null);\n    return null;\n};\n";
    let (lexer, deep) = records(source);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{}", verdict.detail());
    let closure = deep.symbols.iter().find(|row| row.name == "cb").expect("the closure's symbol");
    assert!(closure.events.contains("[\"a\",5,[\"self.x\"],[\"n\",\"true\"]"), "{}", closure.events);
}
