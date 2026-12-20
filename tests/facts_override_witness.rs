//! An override or protocol witness is used by the framework that calls the
//! base member, not by the file that declares it.
//!
//! A class that extends a base and redeclares one of its methods (Dart's
//! `@override`, Swift's `override func`) has no textual caller: the base type
//! is what the runtime calls through. The graph records the witness edge from
//! the override to the base member so the declaration is not read as dead.
//!
//! Dart's deep reader opens a symbol only for a class, not for each member, so
//! the Dart case is pinned through the lexer record, which does carry the
//! member symbols; Swift's deep reader carries them and runs on the deep path.
//!
//! Run with `cargo test --features "deep parser" --test facts_override_witness`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-override-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self, path: &str) -> String {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache", path])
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
    json.contains(&edge)
}

#[test]
fn a_dart_override_references_its_base_member() {
    let source = "\
class Base {
  void run() {}
}

class Child extends Base {
  @override
  void run() {}
}
";
    let json = Tree::new("dart", &[("override.dart", source)]).json("--lexer");
    assert!(has_edge(&json, "override.dart:Child.run", "override.dart:Base.run"), "{json}");
    assert!(json.contains(r#""kind":"inherit""#), "{json}");
}

#[test]
fn a_swift_override_references_its_base_member() {
    let source = "\
class Base {
    func run() {}
}

class Child: Base {
    override func run() {}
}
";
    let json = Tree::new("swift", &[("override.swift", source)]).json("--deep");
    assert!(has_edge(&json, "override.swift:Child.run", "override.swift:Base.run"), "{json}");
    assert!(json.contains(r#""kind":"inherit""#), "{json}");
}
