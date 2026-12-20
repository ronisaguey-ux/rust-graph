//! Barrel re-exports reference every symbol they forward.
//!
//! `export * from './a'` references all of a's exports, `export { a, b as c }`
//! references a and b (c is the local alias), and `export * as ns` references
//! the target module. A chain forwards through each barrel, and a name the
//! target does not export stays unreferenced.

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
        let dir = std::env::temp_dir().join(format!("rust-graph-barrels-{}-{name}-{serial}", std::process::id()));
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

#[test]
fn a_star_reexport_references_every_export() {
    let json = Tree::new(
        "star",
        &[
            ("a.js", "export function foo() {}\nexport function bar() {}\n"),
            ("b.js", "export * from './a';\n"),
        ],
    )
    .json();
    for name in ["foo", "bar"] {
        assert!(has_edge(&json, "b.js:<module>", &format!("a.js:{name}"), "include"), "{name}: {json}");
    }
}

#[test]
fn a_named_reexport_with_an_alias_references_the_source_names() {
    let json = Tree::new(
        "named",
        &[
            ("a.js", "export function a() {}\nexport function b() {}\n"),
            ("barrel.js", "export { a, b as c } from './a';\n"),
        ],
    )
    .json();
    for name in ["a", "b"] {
        assert!(has_edge(&json, "barrel.js:<module>", &format!("a.js:{name}"), "include"), "{name}: {json}");
    }
    assert!(!has_edge(&json, "barrel.js:<module>", "a.js:c", "include"), "the alias is not a target: {json}");
}

#[test]
fn a_namespace_reexport_references_the_module() {
    let json = Tree::new(
        "namespace",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "export * as ns from './a';\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<module>", "a.js:<module>", "include"), "{json}");
}

#[test]
fn a_chain_forwards_through_each_barrel() {
    let json = Tree::new(
        "chain",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "export * from './a';\n"),
            ("c.js", "export * from './b';\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<module>", "a.js:foo", "include"), "{json}");
    assert!(has_edge(&json, "c.js:<module>", "a.js:foo", "include"), "{json}");
}

#[test]
fn missing_names_and_modules_stay_unreferenced() {
    let json = Tree::new(
        "missing-name",
        &[
            ("a.js", "export function other() {}\n"),
            ("b.js", "export { missing } from './a';\n"),
        ],
    )
    .json();
    assert!(!has_edge(&json, "b.js:<module>", "a.js:other", "include"), "an unrelated name: {json}");
    assert!(!json.contains(r#""callee":"a.js:missing""#), "a missing name: {json}");

    let json = Tree::new(
        "missing-default",
        &[("x.js", "export function foo() {}\n"), ("y.js", "import def from './x';\ndef();\n")],
    )
    .json();
    assert!(!json.contains(r#""callee":"x.js:foo""#), "a default import with no default export: {json}");

    let json = Tree::new("missing-module", &[("z.js", "export * from './nowhere';\n")]).json();
    assert!(!json.contains(r#""caller":"z.js:<module>","callee""#), "an unresolved module: {json}");
}
