//! An export table is a reference to the symbols it names.
//!
//! Nothing calls `foo` in `__all__ = ["foo"]` or `module.exports = { foo }`,
//! but the name is the package's API: an outside caller reaches the symbol
//! through the table. The graph records that reference as an `include` edge
//! from the module, so the UNUSED rule does not read the declaration as dead.
//! A module-level `if __name__ == "__main__":` block is the other entry: the
//! names it calls are reachable even when nothing else calls them.
//!
//! Run with `cargo test --features "deep parser" --test facts_export_tables`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-exports-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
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
fn a_python_all_table_and_main_guard_are_references() {
    let source = "\
def foo():
    pass

def bar():
    pass

def main():
    start()

__all__ = [\"foo\", \"bar\"]

if __name__ == \"__main__\":
    main()
";
    let json = Tree::new("python", &[("a.py", source)]).json();
    assert!(has_edge(&json, "a.py:<module>", "a.py:foo", "include"), "{json}");
    assert!(has_edge(&json, "a.py:<module>", "a.py:bar", "include"), "{json}");
    assert!(has_edge(&json, "a.py:<module>", "a.py:main", "call"), "{json}");
}

#[test]
fn a_commonjs_export_object_references_its_members() {
    let source = "function foo() {}\nfunction bar() {}\nmodule.exports = { foo, bar };\n";
    let json = Tree::new("commonjs", &[("a.js", source)]).json();
    assert!(has_edge(&json, "a.js:<module>", "a.js:foo", "include"), "{json}");
    assert!(has_edge(&json, "a.js:<module>", "a.js:bar", "include"), "{json}");
}

#[test]
fn an_export_default_object_references_its_members() {
    let source = "function baz() {}\nexport default { baz };\n";
    let json = Tree::new("esm", &[("a.ts", source)]).json();
    assert!(has_edge(&json, "a.ts:<module>", "a.ts:baz", "include"), "{json}");
}
