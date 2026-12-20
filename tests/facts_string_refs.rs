//! A string can be the only reference to a symbol.
//!
//! A dispatch table, `getattr(obj, "name")` and `globals()["name"]` name a
//! declaration without spelling it as an identifier. The reader records a call
//! reference for a string that sits in one of those positions, and for nothing
//! else: an unrelated string with the same text stays unbound.
//!
//! Run with `cargo test --features "deep parser" --test facts_string_refs`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-stringrefs-{}-{name}", std::process::id()));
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

fn has_edge(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"call""#))
}

#[test]
fn a_string_in_a_reference_position_names_its_symbol() {
    let source = "\
def open_file():
    pass

def close_file():
    pass

def unused_target():
    pass

handlers = {\"open\": \"open_file\", \"close\": \"close_file\"}
HANDLERS = [\"open_file\"]
getattr(self, \"close_file\")
globals()[\"open_file\"]
message = \"unused_target\"
\"\"\"unused_target\"\"\"
print(\"unused_target\")
";
    let json = Tree::new("python", &[("a.py", source)]).json();
    assert!(has_edge(&json, "a.py:<module>", "a.py:open_file"), "{json}");
    assert!(has_edge(&json, "a.py:<module>", "a.py:close_file"), "{json}");
    assert!(!has_edge(&json, "a.py:<module>", "a.py:unused_target"), "{json}");
}
