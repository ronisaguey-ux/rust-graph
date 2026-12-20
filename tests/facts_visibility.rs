//! Exported declarations carry their visibility into the facts.
//!
//! The UNUSED rule can only exempt a library's public API when the graph says
//! which declarations are public. Each reader records the marker its language
//! uses: JS/TS `export`, Dart's no-leading-underscore convention, Swift's
//! explicit `public`/`open`, and Rust's unrestricted `pub`. The default is
//! private, so a reader that misses a marker under-reports, never over-reports.
//!
//! Run with `cargo test --features "deep parser" --test facts_visibility`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-visibility-{}-{name}", std::process::id()));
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

/// The symbol row for `id`, as one line of the graph's JSON.
fn row<'a>(json: &'a str, id: &str) -> &'a str {
    let needle = format!(r#""id":"{id}""#);
    json.lines().find(|line| line.contains(&needle)).unwrap_or_else(|| panic!("no row for {id}\n{json}"))
}

fn is_public(json: &str, id: &str) -> bool {
    row(json, id).contains(r#""visibility":"public""#)
}

#[test]
fn a_javascript_export_is_public_and_a_plain_function_is_not() {
    let source = "export function api() {}\nfunction local() {}\n";
    let json = Tree::new("js", &[("vis.js", source)]).json("--deep");
    assert!(is_public(&json, "vis.js:api"), "{}", row(&json, "vis.js:api"));
    assert!(!is_public(&json, "vis.js:local"), "{}", row(&json, "vis.js:local"));
}

#[test]
fn a_dart_member_is_public_unless_its_name_starts_with_an_underscore() {
    let source = "class Api {\n  void run() {}\n  void _hidden() {}\n}\n";
    let json = Tree::new("dart", &[("vis.dart", source)]).json("--lexer");
    assert!(is_public(&json, "vis.dart:Api.run"), "{}", row(&json, "vis.dart:Api.run"));
    assert!(!is_public(&json, "vis.dart:Api._hidden"), "{}", row(&json, "vis.dart:Api._hidden"));
}

#[test]
fn a_swift_public_modifier_is_public_and_the_default_is_internal() {
    let source = "public class Api {\n    public func run() {}\n    func hidden() {}\n}\n";
    let json = Tree::new("swift", &[("vis.swift", source)]).json("--deep");
    assert!(is_public(&json, "vis.swift:Api"), "{}", row(&json, "vis.swift:Api"));
    assert!(is_public(&json, "vis.swift:Api.run"), "{}", row(&json, "vis.swift:Api.run"));
    assert!(!is_public(&json, "vis.swift:Api.hidden"), "{}", row(&json, "vis.swift:Api.hidden"));
}

#[test]
fn a_rust_pub_is_public_but_a_restricted_pub_is_not() {
    let source = "pub fn api() {}\nfn local() {}\npub(crate) fn restricted() {}\n";
    let json = Tree::new("rust", &[("vis.rs", source)]).json("--deep");
    assert!(is_public(&json, "vis.rs:api"), "{}", row(&json, "vis.rs:api"));
    assert!(!is_public(&json, "vis.rs:local"), "{}", row(&json, "vis.rs:local"));
    assert!(!is_public(&json, "vis.rs:restricted"), "{}", row(&json, "vis.rs:restricted"));
}
