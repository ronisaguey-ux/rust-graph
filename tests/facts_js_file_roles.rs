//! A file's role is read from its path, and test-like files are roots.
//!
//! Definitions in test, example, bench, story and fixture files exist to be
//! run by a runner, so the module references them. Only whole directory
//! components and dotted suffixes count: `contest.ts` and
//! `src/testing-utils.ts` are production files, and their definitions are not
//! rooted.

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
        let dir = std::env::temp_dir().join(format!("rust-graph-roles-{}-{name}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            let path = dir.join(file);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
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

fn has_include(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"include""#))
}

#[test]
fn each_test_like_role_roots_its_definitions() {
    let json = Tree::new(
        "roles",
        &[
            ("tests/a.js", "function testSymbol() {}\ndescribe('x', () => { function inner() {} });\n"),
            ("examples/b.js", "function exampleSymbol() {}\n"),
            ("bench/c.js", "function benchSymbol() {}\n"),
            ("src/d.stories.js", "function storySymbol() {}\n"),
            ("fixtures/e.js", "function fixtureSymbol() {}\n"),
        ],
    )
    .json();
    for (file, symbol) in [
        ("tests/a.js", "testSymbol"),
        ("tests/a.js", "inner"),
        ("examples/b.js", "exampleSymbol"),
        ("bench/c.js", "benchSymbol"),
        ("src/d.stories.js", "storySymbol"),
        ("fixtures/e.js", "fixtureSymbol"),
    ] {
        assert!(
            has_include(&json, &format!("{file}:<module>"), &format!("{file}:{symbol}")),
            "{file}:{symbol} is not a root: {json}"
        );
    }
}

#[test]
fn names_that_only_contain_test_are_production() {
    let json = Tree::new(
        "false-positives",
        &[
            ("contest.ts", "function contestHelper() {}\n"),
            ("src/testing-utils.ts", "function testingHelper() {}\n"),
            ("src/app.js", "function productionHelper() {}\n"),
        ],
    )
    .json();
    for (file, symbol) in [
        ("contest.ts", "contestHelper"),
        ("src/testing-utils.ts", "testingHelper"),
        ("src/app.js", "productionHelper"),
    ] {
        assert!(
            !has_include(&json, &format!("{file}:<module>"), &format!("{file}:{symbol}")),
            "{file}:{symbol} was rooted: {json}"
        );
    }
}
