//! cfg-gated items are all analysed: the graph has no cfg evaluation.
//!
//! `#[cfg(feature = "x")] mod imp;` and `#[cfg(unix)] mod unix_impl;` declare
//! both modules whichever branch compiles; a gated glob import expands like an
//! ungated one; a `#[cfg(test)] mod tests { use super::*; }` reaches its parent's
//! items; two cfg-exclusive modules that both declare `x` leave a call `x()`
//! ambiguous instead of binding both; and a `#[cfg(any())]` item that never
//! compiles is still walked.
//!
//! Run with `cargo test --features "deep parser" --test facts_rust_cfg_refs`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-rscfg-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            let target = dir.join(file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, source).unwrap();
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
fn every_cfg_gated_module_declaration_is_read() {
    let main = r#"
#[cfg(feature = "x")]
mod imp;

#[cfg(unix)]
mod unix_impl;

fn run() {}
"#;
    let imp = "pub fn from_imp() {}\n";
    let unix = "pub fn from_unix() {}\n";
    let json = Tree::new("mods", &[("main.rs", main), ("imp.rs", imp), ("unix_impl.rs", unix)]).json();
    for name in ["imp", "unix_impl", "from_imp", "from_unix"] {
        assert!(json.contains(&format!(r#""name":"{name}""#)), "the cfg-gated module {name} is in the graph: {json}");
    }
}

#[test]
fn a_cfg_gated_glob_import_expands_like_an_ungated_one() {
    let main = r#"
mod a;

#[cfg(target_os = "linux")]
use crate::a::*;

fn run() {
    helper();
}
"#;
    let a = "pub fn helper() {}\n";
    let json = Tree::new("glob", &[("main.rs", main), ("a.rs", a)]).json();
    assert!(has_edge(&json, "main.rs:run", "a.rs:helper"), "the gated glob still binds helper: {json}");
}

#[test]
fn a_cfg_test_module_reaches_its_parent_through_super_glob() {
    let source = r#"
fn parent_item() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it() {
        parent_item();
    }
}
"#;
    let json = Tree::new("testmod", &[("a.rs", source)]).json();
    assert!(
        has_edge(&json, "a.rs:tests.it", "a.rs:parent_item"),
        "use super::* in a cfg(test) module references the parent's item: {json}"
    );
}

#[test]
fn two_cfg_exclusive_modules_leave_a_shared_name_ambiguous() {
    let source = r#"
#[cfg(unix)]
mod a {
    pub fn x() {}
}

#[cfg(windows)]
mod b {
    pub fn x() {}
}

#[cfg(unix)]
use a::*;

#[cfg(windows)]
use b::*;

fn run() {
    x();
}
"#;
    let json = Tree::new("ambiguous", &[("a.rs", source)]).json();
    assert!(json.contains(r#""name":"x""#), "both branches declare x: {json}");
    assert!(!has_edge(&json, "a.rs:run", "a.rs:a.x"), "x is not spuriously a.x: {json}");
    assert!(!has_edge(&json, "a.rs:run", "a.rs:b.x"), "x is not spuriously b.x: {json}");
}

#[test]
fn a_cfg_any_item_that_never_compiles_is_still_walked() {
    let source = r#"
fn used() {}

#[cfg(any())]
fn never() {
    used();
}
"#;
    let json = Tree::new("never", &[("a.rs", source)]).json();
    assert!(json.contains(r#""name":"never""#), "the never-compiled item is a symbol: {json}");
    assert!(has_edge(&json, "a.rs:never", "a.rs:used"), "its body is still read: {json}");
}
