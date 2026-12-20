//! A string can be the only reference to a symbol.
//!
//! A dispatch table, `getattr(obj, "name")` and `globals()["name"]` name a
//! declaration without spelling it as an identifier. The reader records a call
//! reference for a string that sits in one of those positions, and for nothing
//! else: an unrelated string with the same text stays unbound.
//!
//! Run with `cargo test --features "deep parser" --test facts_string_refs`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-stringrefs-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self) -> String {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache", "--deep"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn has_edge(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"call""#))
}

#[test]
fn a_string_in_a_reference_position_names_its_symbol() {
    let source = "\
def open_file():
    pass

def close_file():
    pass

def unused_target():
    pass

handlers = {\"open\": \"open_file\", \"close\": \"close_file\"}
HANDLERS = [\"open_file\"]
getattr(self, \"close_file\")
globals()[\"open_file\"]
message = \"unused_target\"
\"\"\"unused_target\"\"\"
print(\"unused_target\")
";
    let json = Tree::new("python", &[("a.py", source)]).json();
    assert!(has_edge(&json, "a.py:<module>", "a.py:open_file"), "{json}");
    assert!(has_edge(&json, "a.py:<module>", "a.py:close_file"), "{json}");
    assert!(!has_edge(&json, "a.py:<module>", "a.py:unused_target"), "{json}");
}
#[test]
fn js_and_ts_string_keys_name_their_symbols() {
    let js = "\
function open_file() {}
function close_file() {}
function unused_target() {}
const handlers = { \"open\": \"open_file\" };
window[\"close_file\"];
console.log(\"unused_target\");
const message = \"unused_target\";
";
    let ts = "\
function ts_target() {}
function unused_target_ts() {}
const table = { \"go\": \"ts_target\" };
obj[\"ts_target\"];
console.log(\"unused_target_ts\");
";
    let json = Tree::new("jsts", &[("a.js", js), ("b.ts", ts)]).json();
    assert!(has_edge(&json, "a.js:<module>", "a.js:open_file"), "{json}");
    assert!(has_edge(&json, "a.js:<module>", "a.js:close_file"), "{json}");
    assert!(!has_edge(&json, "a.js:<module>", "a.js:unused_target"), "{json}");
    assert!(has_edge(&json, "b.ts:<module>", "b.ts:ts_target"), "{json}");
    assert!(!has_edge(&json, "b.ts:<module>", "b.ts:unused_target_ts"), "{json}");
}

#[test]
fn ruby_dynamic_dispatch_names_its_symbols() {
    let source = "\
def open_file; end
def close_file; end
def unused_target; end
send(:open_file)
public_send(\"close_file\")
method(:open_file)
handlers = { \"open\" => :close_file }
# unused_target
puts(\"Unused_target\")
message = \"unused_target_x\"
";
    let json = Tree::new("ruby", &[("a.rb", source)]).json();
    assert!(has_edge(&json, "a.rb:<module>", "a.rb:open_file"), "{json}");
    assert!(has_edge(&json, "a.rb:<module>", "a.rb:close_file"), "{json}");
    assert!(!has_edge(&json, "a.rb:<module>", "a.rb:unused_target"), "{json}");
}
#[test]
fn go_string_keys_and_method_names_are_references_but_tags_are_not() {
    let source = "\
package main

func Reflected() {}
func Keyed() {}
func Unused() {}

var m = map[string]func(){}
var h = reflect.ValueOf(x).MethodByName(\"Reflected\")
var k = m[\"Keyed\"]

type T struct {
    Name string `json:\"Unused\"`
}

func log2() { println(\"Unused\") }
";
    let json = Tree::new("go", &[("a.go", source)]).json();
    assert!(has_edge(&json, "a.go:<module>", "a.go:Reflected"), "{json}");
    assert!(has_edge(&json, "a.go:<module>", "a.go:Keyed"), "{json}");
    assert!(!has_edge(&json, "a.go:<module>", "a.go:Unused"), "{json}");
}

#[test]
fn java_and_kotlin_reflective_names_and_method_references_are_references() {
    let java = "\
package com.example;

class Target {}

class Api {
    void foo() {}

    void use() throws Exception {
        Class.forName(\"com.example.Target\");
        getClass().getMethod(\"foo\");
        Runnable r = this::foo;
    }
}
";
    let kotlin = "\
class KTarget

class KApi {
    fun bar() {}

    fun use() {
        Class.forName(\"KTarget\")
        this::bar
    }
}

fun unusedTarget() {}

@Suppress(\"unusedTarget\")
fun annotated() {
    println(\"unusedTarget\")
}
";
    let json = Tree::new("jvm", &[("Api.java", java), ("Api.kt", kotlin)]).json();
    assert!(has_edge(&json, "Api.java:Api.use", "Api.java:Target"), "{json}");
    assert!(has_edge(&json, "Api.java:Api.use", "Api.java:Api.foo"), "{json}");
    assert!(has_edge(&json, "Api.kt:KApi.use", "Api.kt:KTarget"), "{json}");
    assert!(has_edge(&json, "Api.kt:KApi.use", "Api.kt:KApi.bar"), "{json}");
    assert!(!has_edge(&json, "Api.kt:<module>", "Api.kt:unusedTarget"), "{json}");
}
