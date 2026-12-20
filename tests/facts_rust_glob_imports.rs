//! A Rust glob import is a set of name bindings.
//!
//! `use super::*;` or `use crate::foo::*;` brings the target module's items
//! into scope without naming them, so a reference through the glob has no
//! textual import to follow and the item looked dead. The resolver expands a
//! glob on demand: when a name is unresolved in a module it checks the globs'
//! targets, keeping only what Rust visibility allows from the importing
//! module. One candidate binds; two different ones stay unresolved.
//!
//! Run with `cargo test --features "deep parser" --test facts_rust_glob_imports`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-glob-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            let path = dir.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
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

/// One edge row with this caller, callee and kind.
fn edge(json: &str, caller: &str, callee: &str) -> bool {
    let caller = format!("\"caller\":\"{caller}\"");
    let callee = format!("\"callee\":\"{callee}\"");
    json.lines().any(|line| line.contains(&caller) && line.contains(&callee))
}

#[test]
fn super_glob_binds_the_parent_modules_items() {
    let json = Tree::new(
        "super",
        &[
            ("src/lib.rs", "mod a;\npub fn helper() {}\nfn secret() {}\n"),
            ("src/a.rs", "use super::*;\npub fn run() { helper(); secret(); }\n"),
        ],
    )
    .json();
    assert!(edge(&json, "src/a.rs:run", "src/lib.rs:helper"), "{json}");
    // A child module may see the parent's private names.
    assert!(edge(&json, "src/a.rs:run", "src/lib.rs:secret"), "{json}");
}

#[test]
fn a_sibling_glob_keeps_only_public_items() {
    let json = Tree::new(
        "sibling",
        &[
            ("src/lib.rs", "mod foo;\nmod bar;\n"),
            ("src/foo.rs", "pub fn open_fn() {}\nfn closed_fn() {}\n"),
            ("src/bar.rs", "use crate::foo::*;\npub fn run() { open_fn(); closed_fn(); }\n"),
        ],
    )
    .json();
    assert!(edge(&json, "src/bar.rs:run", "src/foo.rs:open_fn"), "{json}");
    // Private to foo: not visible from its sibling bar.
    assert!(!edge(&json, "src/bar.rs:run", "src/foo.rs:closed_fn"), "{json}");
}

#[test]
fn two_globs_for_one_name_stay_unresolved() {
    let json = Tree::new(
        "ambiguous",
        &[
            ("src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
            ("src/a.rs", "pub fn shared() {}\n"),
            ("src/b.rs", "pub fn shared() {}\n"),
            ("src/c.rs", "use crate::a::*;\nuse crate::b::*;\npub fn run() { shared(); }\n"),
        ],
    )
    .json();
    assert!(!edge(&json, "src/c.rs:run", "src/a.rs:shared"), "{json}");
    assert!(!edge(&json, "src/c.rs:run", "src/b.rs:shared"), "{json}");
}

#[test]
fn an_explicit_import_beats_a_glob() {
    let json = Tree::new(
        "explicit",
        &[
            ("src/lib.rs", "mod a;\nmod b;\nmod c;\n"),
            ("src/a.rs", "pub fn shared() {}\n"),
            ("src/b.rs", "pub fn shared() {}\n"),
            ("src/c.rs", "use crate::a::shared;\nuse crate::b::*;\npub fn run() { shared(); }\n"),
        ],
    )
    .json();
    assert!(edge(&json, "src/c.rs:run", "src/a.rs:shared"), "{json}");
    assert!(!edge(&json, "src/c.rs:run", "src/b.rs:shared"), "{json}");
}

#[test]
fn a_local_definition_shadows_the_glob() {
    let json = Tree::new(
        "shadow",
        &[
            ("src/lib.rs", "mod b;\npub fn helper() {}\n"),
            ("src/b.rs", "use super::*;\nfn helper() {}\npub fn run() { helper(); }\n"),
        ],
    )
    .json();
    assert!(edge(&json, "src/b.rs:run", "src/b.rs:helper"), "{json}");
    assert!(!edge(&json, "src/b.rs:run", "src/lib.rs:helper"), "{json}");
}
