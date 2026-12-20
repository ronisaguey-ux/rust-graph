//! Library or application: the fact that decides whether a public name is a
//! root.
//!
//! A library's public API is reachable from outside the tree, so it roots
//! reachability; an application's public members are not automatically roots.
//! Each file's source row carries its package's kind, inferred from the
//! manifests and entry files around it:
//!
//! | ecosystem | library | binary |
//! | --- | --- | --- |
//! | Rust | `[lib]` or `src/lib.rs` | `[[bin]]` or only `src/main.rs` |
//! | Node | `main`/`module`/`exports`/`types` | no entry field |
//! | Go | `package <name>` | `package main` |
//! | Python | an ancestor `__init__.py` | a lone `__main__.py` |
//! | JVM | `java-library` / jar packaging | application plugins |
//!
//! No manifest means `unknown`, never a guess.
//!
//! Run with `cargo test --features "deep parser" --test facts_package_kind`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-package-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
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

/// The `package_kind` on a file's source row.
fn kind(json: &str, path: &str) -> String {
    let needle = format!("\"path\":\"{path}\"");
    let line = json
        .lines()
        .find(|line| line.contains(&needle))
        .unwrap_or_else(|| panic!("no source row for {path}"));
    let at = line.find("\"package_kind\":\"").unwrap_or_else(|| panic!("no package_kind in {line}"));
    let rest = &line[at + "\"package_kind\":\"".len()..];
    rest[..rest.find('"').unwrap()].to_string()
}

#[test]
fn a_packages_role_is_read_from_its_manifest() {
    let json = Tree::new(
        "ecosystems",
        &[
            // A crate with both targets is a library: the bin is a target too.
            ("rust-lib/Cargo.toml", "[package]\nname = \"rust-lib\"\n"),
            ("rust-lib/src/lib.rs", "pub fn api() {}\n"),
            ("rust-lib/src/main.rs", "fn main() {}\n"),
            // A bin-only crate is not a library.
            ("rust-bin/Cargo.toml", "[package]\nname = \"rust-bin\"\n"),
            ("rust-bin/src/main.rs", "fn main() {}\n"),
            ("node-lib/package.json", "{\"name\":\"node-lib\",\"main\":\"index.js\"}\n"),
            ("node-lib/index.ts", "export const one = 1;\n"),
            ("node-app/package.json", "{\"name\":\"node-app\",\"private\":true}\n"),
            ("node-app/app.ts", "const two = 2;\n"),
            ("go-bin/main.go", "package main\n\nfunc main() {}\n"),
            ("go-lib/lib.go", "package lib\n\nfunc F() {}\n"),
            ("py-lib/__init__.py", ""),
            ("py-lib/mod.py", "x = 1\n"),
            ("py-main/__main__.py", "print(1)\n"),
            ("jvm-app/build.gradle", "plugins { id 'com.android.application' }\n"),
            ("jvm-app/A.java", "class A {}\n"),
            ("jvm-lib/build.gradle", "plugins { id 'java-library' }\n"),
            ("jvm-lib/B.java", "class B {}\n"),
            // No manifest anywhere: unknown, not a guess.
            ("plain/x.py", "x = 1\n"),
        ],
    )
    .json();
    assert_eq!(kind(&json, "rust-lib/src/lib.rs"), "library");
    assert_eq!(kind(&json, "rust-lib/src/main.rs"), "library");
    assert_eq!(kind(&json, "rust-bin/src/main.rs"), "binary");
    assert_eq!(kind(&json, "node-lib/index.ts"), "library");
    assert_eq!(kind(&json, "node-app/app.ts"), "binary");
    assert_eq!(kind(&json, "go-bin/main.go"), "binary");
    assert_eq!(kind(&json, "go-lib/lib.go"), "library");
    assert_eq!(kind(&json, "py-lib/mod.py"), "library");
    assert_eq!(kind(&json, "py-main/__main__.py"), "binary");
    assert_eq!(kind(&json, "jvm-app/A.java"), "binary");
    assert_eq!(kind(&json, "jvm-lib/B.java"), "library");
    assert_eq!(kind(&json, "plain/x.py"), "unknown");
}
