//! CommonJS exports, dynamic import and literal computed access.
//!
//! `require('./a')` binds the module, so `x.foo()` reaches `a`'s `foo`;
//! `module.exports = { foo }`, `module.exports.foo = foo` and
//! `exports.bar = bar` are the export table. `import('./a').then(m => m.foo())`
//! binds the callback parameter as the namespace. A computed access with a
//! literal key names the member, while `obj[k]` names nothing and a missing
//! module or member stays unresolved.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rust-graph-commonjs-{}-{name}-{serial}", std::process::id()));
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

fn has_edge(json: &str, caller: &str, callee: &str, kind: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(&format!(r#""kind":"{kind}""#)))
}

fn has_call(json: &str, caller: &str, callee: &str, line: u32) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}","line":{line}"#);
    json.contains(&edge)
}

#[test]
fn require_binds_the_module_and_its_exports() {
    let json = Tree::new(
        "require",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "const x = require('./a');\nx.foo();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<module>", "a.js:foo", "call"), "{json}");

    let json = Tree::new(
        "exports-object",
        &[
            ("a.js", "function foo() {}\nmodule.exports = { foo };\n"),
            ("b.js", "const x = require('./a');\nx.foo();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "a.js:<module>", "a.js:foo", "include"), "{json}");
    assert!(has_edge(&json, "b.js:<module>", "a.js:foo", "call"), "{json}");
}

#[test]
fn member_exports_are_declared() {
    for (name, source, callee) in [
        ("module", "function foo() {}\nmodule.exports.foo = foo;\n", "foo"),
        ("exports", "function bar() {}\nexports.bar = bar;\n", "bar"),
    ] {
        let json = Tree::new(
            name,
            &[( "a.js", source), ("b.js", &format!("const x = require('./a');\nx.{callee}();\n"))],
        )
        .json();
        assert!(has_edge(&json, "b.js:<module>", &format!("a.js:{callee}"), "call"), "{name}: {json}");
    }
}

#[test]
fn a_dynamic_import_binds_the_namespace_parameter() {
    let json = Tree::new(
        "dynamic",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "import('./a').then(m => m.foo());\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<anonymous>@1", "a.js:foo", "call"), "{json}");
}

#[test]
fn missing_modules_and_members_stay_unresolved() {
    let json = Tree::new(
        "missing",
        &[("b.js", "const x = require('./missing');\nx.notThere();\nconst o = { method: 1 };\no[\"method\"];\n")],
    )
    .json();
    assert!(!has_edge(&json, "b.js:<module>", "b.js:notThere", "call"), "{json}");
    assert!(!has_edge(&json, "b.js:<module>", "b.js:method", "call"), "an object value bound: {json}");
}

#[test]
fn a_literal_computed_key_names_the_member() {
    let json = Tree::new(
        "computed",
        &[(
            "a.js",
            "class A {\n  method() { return 1; }\n}\nconst obj = new A();\nobj[\"method\"]();\nobj[`method`]();\nobj[k]();\n",
        )],
    )
    .json();
    assert!(has_call(&json, "a.js:<module>", "a.js:A.method", 5), "{json}");
    assert!(has_call(&json, "a.js:<module>", "a.js:A.method", 6), "{json}");
    assert!(!has_call(&json, "a.js:<module>", "a.js:A.method", 7), "a non-literal key bound: {json}");
}
