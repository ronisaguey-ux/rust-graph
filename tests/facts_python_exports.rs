//! Python public API: an exported name is a root reference.
//!
//! A name in `__all__`, a re-export in `__init__.py` (plain or aliased), and a
//! public top-level name of a library package are reachable API. A private
//! name, a name in `__all__` that is not defined, and a file under `scripts/`
//! are not.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-pyexports-{}-{name}", std::process::id()));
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

fn has_include(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"include""#))
}

#[test]
fn all_names_a_defined_symbol_as_a_root() {
    let json = Tree::new("all", &[("pkg/api.py", "def kept():\n    pass\n\ndef other():\n    pass\n\n__all__ = [\"kept\", \"missing\"]\n")]).json();
    assert!(has_include(&json, "pkg/api.py:<module>", "pkg/api.py:kept"), "{json}");
    assert!(!has_include(&json, "pkg/api.py:<module>", "pkg/api.py:missing"), "{json}");
}

#[test]
fn init_reexports_reference_the_defining_module() {
    let json = Tree::new(
        "reexport",
        &[
            ("pkg/__init__.py", "from .mod import kept\nfrom .mod import kept as public_name\nfrom .mod import _hidden\n"),
            ("pkg/mod.py", "def kept():\n    pass\n\ndef _hidden():\n    pass\n"),
        ],
    )
    .json();
    for caller in ["pkg/__init__.py:<module>"] {
        assert!(has_include(&json, caller, "pkg/mod.py:kept"), "kept re-exported: {json}");
        assert!(!has_include(&json, caller, "pkg/mod.py:_hidden"), "a private re-export is not API: {json}");
    }
}

#[test]
fn a_public_top_level_name_of_a_library_package_is_api() {
    let json = Tree::new(
        "public",
        &[
            ("pkg/__init__.py", ""),
            ("pkg/mod.py", "def kept():\n    pass\n\ndef _hidden():\n    pass\n"),
        ],
    )
    .json();
    assert!(has_include(&json, "pkg/mod.py:<module>", "pkg/mod.py:kept"), "{json}");
    assert!(!has_include(&json, "pkg/mod.py:<module>", "pkg/mod.py:_hidden"), "{json}");
}

#[test]
fn a_script_layout_is_not_a_library_package() {
    let json = Tree::new(
        "scripts",
        &[
            ("scripts/__init__.py", ""),
            ("scripts/foo.py", "def helper():\n    pass\n"),
        ],
    )
    .json();
    assert!(!has_include(&json, "scripts/foo.py:<module>", "scripts/foo.py:helper"), "{json}");
}
