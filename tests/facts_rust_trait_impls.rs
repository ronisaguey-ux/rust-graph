//! Trait impl methods are invoked through the trait, not by their own name.
//!
//! `impl Draw for Widget { fn draw }` is reached by every `Draw::draw`/dyn
//! dispatch, so the resolver records an inherit edge from the impl method to
//! the trait's declaration: the witness is not dead. An inherent method has no
//! such base.
//!
//! A derived trait generates its impl: no `X.clone` symbol exists, so
//! `x.clone()` stays a member-qualified call instead of binding to an
//! unrelated function named `clone`. A `dyn Trait` call names the trait
//! method, never every impl of it.
//!
//! Run with `cargo test --features "deep parser" --test facts_rust_trait_impls`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-rsttrait-{}-{name}", std::process::id()));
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

fn has_edge(json: &str, caller: &str, callee: &str, kind: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(&format!(r#""kind":"{kind}""#)))
}

#[test]
fn a_local_trait_impl_method_is_linked_to_the_trait_method() {
    let source = r#"
trait Speaker {
    fn speak(&self);
}

struct Dog;

impl Speaker for Dog {
    fn speak(&self) {}
}
"#;
    let json = Tree::new("local", &[("a.rs", source)]).json();
    assert!(has_edge(&json, "a.rs:Dog.speak", "a.rs:Speaker.speak", "inherit"), "{json}");
}

#[test]
fn an_inherent_method_has_no_inherit_edge() {
    let source = r#"
struct X;

impl X {
    fn helper(&self) {}
}
"#;
    let json = Tree::new("inherent", &[("a.rs", source)]).json();
    assert!(!json.lines().any(|line| line.contains(r#""caller":"a.rs:X.helper""#) && line.contains(r#""kind":"inherit""#)), "{json}");
}

#[test]
fn a_derived_method_does_not_bind_to_an_unrelated_function() {
    let source = r#"
#[derive(Clone)]
struct X;

fn clone() {}

fn run(x: X) {
    x.clone();
}
"#;
    let json = Tree::new("derive", &[("a.rs", source)]).json();
    assert!(!json.contains(r#""key":"X.clone""#), "derive generates no symbol here: {json}");
    assert!(!has_edge(&json, "a.rs:run", "a.rs:clone", "call"), "x.clone() is not the free clone: {json}");
}

#[test]
fn a_dyn_call_names_the_trait_not_every_impl() {
    let source = r#"
trait Speak {
    fn speak(&self);
}

struct A;

struct B;

impl Speak for A {
    fn speak(&self) {}
}

impl Speak for B {
    fn speak(&self) {}
}

fn run(t: &dyn Speak) {
    t.speak();
}
"#;
    let json = Tree::new("dyn", &[("a.rs", source)]).json();
    assert!(has_edge(&json, "a.rs:run", "a.rs:Speak.speak", "call"), "a dyn call is the trait method: {json}");
    assert!(!has_edge(&json, "a.rs:run", "a.rs:A.speak", "call"), "not impl A: {json}");
    assert!(!has_edge(&json, "a.rs:run", "a.rs:B.speak", "call"), "not impl B: {json}");
}
