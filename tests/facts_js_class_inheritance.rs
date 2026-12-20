//! Class inheritance, super calls, mixins and prototype helpers.
//!
//! `class B extends A` gives B the base A: `super.m()` references `A.m`,
//! `super()` references `A.constructor`, and an override records both members
//! and an inherit edge. `extends mixin(A)` references the mixin when it is a
//! declared function, and `Object.assign` / `Object.setPrototypeOf` read the
//! object they are given. An unknown base or a missing super member stays open.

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
        let dir = std::env::temp_dir().join(format!("rust-graph-inheritance-{}-{name}-{serial}", std::process::id()));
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

fn has_edge(json: &str, caller: &str, callee: &str, line: u32, kind: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}","line":{line}"#);
    json.lines().any(|row| row.contains(&edge) && row.contains(&format!(r#""kind":"{kind}""#)))
}

#[test]
fn extends_references_super_methods_and_the_constructor() {
    let json = Tree::new(
        "extends",
        &[(
            "a.js",
            "class A {\n  method() { return 1; }\n  constructor() {}\n}\nclass B extends A {\n  method() { return super.method(); }\n  constructor() { super(); }\n}\n",
        )],
    )
    .json();
    assert!(json.contains(r#""symbol":"a.js:A.method""#), "the base member: {json}");
    assert!(json.contains(r#""symbol":"a.js:B.method""#), "the override member: {json}");
    assert!(has_edge(&json, "a.js:B.method", "a.js:A.method", 6, "call"), "{json}");
    assert!(has_edge(&json, "a.js:B.method", "a.js:A.method", 6, "inherit"), "{json}");
    assert!(has_edge(&json, "a.js:B.constructor", "a.js:A.constructor", 7, "call"), "{json}");
    assert!(has_edge(&json, "a.js:B.constructor", "a.js:A.constructor", 7, "inherit"), "{json}");
}

#[test]
fn a_mixin_heritage_references_a_declared_mixin_only() {
    let json = Tree::new(
        "mixin",
        &[("a.js", "function mixin(base) { return base; }\nclass A {}\nclass B extends mixin(A) {}\n")],
    )
    .json();
    assert!(json.contains(r#""caller":"a.js:B","callee":"a.js:mixin""#), "{json}");

    let json = Tree::new(
        "unknown-mixin",
        &[("a.js", "class A {}\nclass B extends unknownMixin(A) {}\n")],
    )
    .json();
    assert!(!json.contains(r#""callee":"a.js:unknownMixin""#), "an unknown mixin was guessed: {json}");
}

#[test]
fn an_unknown_base_or_super_member_stays_open() {
    let json = Tree::new(
        "negative",
        &[(
            "a.js",
            "class A {}\nclass B extends A {\n  m() { return super.missing(); }\n}\nclass C extends Unknown {}\n",
        )],
    )
    .json();
    assert!(!json.contains(r#""callee":"a.js:A.missing""#), "{json}");
    assert!(!json.contains(r#""callee":"a.js:Unknown""#), "{json}");
}

#[test]
fn prototype_helpers_reference_the_object_they_read() {
    let json = Tree::new(
        "prototype",
        &[(
            "a.js",
            "class Proto { method() {} }\nconst obj = {};\nObject.assign(obj, Proto);\nObject.setPrototypeOf(obj, Proto);\n",
        )],
    )
    .json();
    assert!(has_edge(&json, "a.js:<module>", "a.js:Proto", 3, "call"), "{json}");
    assert!(has_edge(&json, "a.js:<module>", "a.js:Proto", 4, "call"), "{json}");
}
