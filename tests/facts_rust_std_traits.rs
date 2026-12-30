//! Methods of external/std trait impls are framework-invoked.
//!
//! `impl Display for X { fn fmt }`, `impl Iterator`, `impl Drop`,
//! `impl From`, `impl Default` and the operator traits (`Add`, `Index`,
//! `PartialEq`, `Deref`) witness a trait declared outside the repo. There is
//! no trait symbol to inherit from, so the impl block references the method
//! with a `framework` edge: the method is reached through the trait, never by
//! its own name, and must not be read as dead.
//!
//! Operators are syntax, not call expressions: `a + b` records no call to
//! `add`. That is honest at the fact level, and the framework edge is what
//! keeps the operator method alive. An inherent method of the same name is a
//! normal member: only a trait impl is framework-invoked.
//!
//! Run with `cargo test --features "deep parser" --test facts_rust_std_traits`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, source: &str) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-rststd-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.rs"), source).unwrap();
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

/// Callees of every edge tagged `framework`.
fn framework_callees(json: &str) -> Vec<String> {
    json.lines()
        .filter(|line| line.contains(r#""kind":"call""#) && line.contains(r#""strategy":"framework""#))
        .filter_map(|line| line.split(r#""callee":""#).nth(1))
        .filter_map(|rest| rest.split('"').next())
        .map(str::to_string)
        .collect()
}

#[test]
fn external_trait_impl_methods_are_framework_invoked() {
    let source = r#"
struct X1;
impl std::fmt::Display for X1 {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "x") }
}

struct X2;
impl Iterator for X2 {
    type Item = i32;
    fn next(&mut self) -> Option<i32> { None }
}

struct X3;
impl Drop for X3 {
    fn drop(&mut self) {}
}

struct X4;
impl From<i32> for X4 {
    fn from(_v: i32) -> Self { X4 }
}

struct X5;
impl Default for X5 {
    fn default() -> Self { X5 }
}
"#;
    let json = Tree::new("std", source).json();
    let callees = framework_callees(&json);
    for callee in ["a.rs:X1.fmt", "a.rs:X2.next", "a.rs:X3.drop", "a.rs:X4.from", "a.rs:X5.default"] {
        assert!(callees.iter().any(|path| path == callee), "{callee} is framework-invoked: {callees:?}");
    }
}

#[test]
fn operator_traits_are_framework_invoked_but_operators_make_no_call() {
    let source = r#"
struct N;
impl std::ops::Add for N {
    type Output = N;
    fn add(self, _other: N) -> N { N }
}
impl std::ops::Index<usize> for N {
    type Output = i32;
    fn index(&self, _i: usize) -> &i32 { &0 }
}
impl PartialEq for N {
    fn eq(&self, _other: &N) -> bool { true }
}
impl std::ops::Deref for N {
    type Target = i32;
    fn deref(&self) -> &i32 { &0 }
}

fn run(a: N, b: N) {
    let _ = a + b;
    let _ = a[0];
    let _ = a == b;
    let _ = *a;
}
"#;
    let json = Tree::new("ops", source).json();
    let callees = framework_callees(&json);
    for callee in ["a.rs:N.add", "a.rs:N.index", "a.rs:N.eq", "a.rs:N.deref"] {
        assert!(callees.iter().any(|path| path == callee), "{callee} is framework-invoked: {callees:?}");
    }
    for callee in ["a.rs:N.add", "a.rs:N.index", "a.rs:N.eq", "a.rs:N.deref"] {
        assert!(
            !json.lines().any(|line| line.contains(r#""caller":"a.rs:run""#) && line.contains(&format!(r#""callee":"{callee}""#))),
            "an operator records no call to {callee}"
        );
    }
}

#[test]
fn an_inherent_method_of_a_trait_method_name_is_not_framework_invoked() {
    let source = r#"
struct X;

impl std::fmt::Display for X {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "x") }
}

impl X {
    fn fmt(&self) -> i32 { 0 }
    fn helper(&self) {}
}
"#;
    let json = Tree::new("inherent", source).json();
    let callees = framework_callees(&json);
    assert_eq!(callees, vec!["a.rs:X.fmt".to_string()], "only the trait impl is framework-invoked: {callees:?}");
    assert!(!json.contains(r#""callee":"a.rs:X.helper""#), "an inherent method is a normal member: {json}");
}
