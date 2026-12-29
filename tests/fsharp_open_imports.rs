//! F# `open` and `open type` import deduplication.
//!
//! Ensures `augment_fsharp` does not emit duplicate imports for plain `open`
//! directives already extracted by the CST walker, and does not emit a bogus
//! `module: "type"` import for `open type Foo.Bar`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-fsopen-{}-{name}", std::process::id()));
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

fn count_import_module(json: &str, module: &str) -> usize {
    let needle = format!(r#""module":"{module}""#);
    json.lines()
        .filter(|line| line.contains(r#""file":"Sample.fs""#) && line.contains(&needle))
        .count()
}

#[test]
fn fsharp_open_imports_are_not_duplicated() {
    let source = "\
module Sample

open System
open System.IO
open Microsoft.IO
open type System.Math

let add x y = x + y
";
    let tree = Tree::new("dedup", &[("Sample.fs", source)]);
    let json = tree.json();

    assert_eq!(count_import_module(&json, "System"), 1, "System duplicated:\n{json}");
    assert_eq!(count_import_module(&json, "System.IO"), 1, "System.IO duplicated:\n{json}");
    assert_eq!(count_import_module(&json, "Microsoft.IO"), 1, "Microsoft.IO duplicated:\n{json}");
    assert_eq!(count_import_module(&json, "System.Math"), 1, "System.Math missing or duplicated:\n{json}");
    assert_eq!(count_import_module(&json, "type"), 0, "bogus `type` import emitted:\n{json}");
}
