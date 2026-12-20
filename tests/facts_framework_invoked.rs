//! A decorator or annotation is a framework's handle on a declaration.
//!
//! The symbol itself has no textual caller when a framework registers it:
//! `@app.route` installs `view`, `@Bean` makes Spring call `bean`. Recording the
//! annotation on the symbol lets the UNUSED rule see the declaration as
//! invoked from outside the tree instead of as dead code.
//!
//! Run with `cargo test --features "deep parser" --test facts_framework_invoked`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-framework-{}-{name}", std::process::id()));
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

fn row<'a>(json: &'a str, id: &str) -> &'a str {
    let needle = format!(r#""id":"{id}""#);
    json.lines().find(|line| line.contains(&needle)).unwrap_or_else(|| panic!("no row for {id}\n{json}"))
}

#[test]
fn a_python_decorator_stays_on_the_decorated_symbol() {
    let source = "@app.route(\"/x\")\ndef view():\n    pass\n\n@cache\ndef load():\n    pass\n\ndef plain():\n    pass\n";
    let json = Tree::new("python", &[("vis.py", source)]).json("--deep");
    assert!(row(&json, "vis.py:view").contains(r#""annotations":["app.route"]"#), "{}", row(&json, "vis.py:view"));
    assert!(row(&json, "vis.py:load").contains(r#""annotations":["cache"]"#), "{}", row(&json, "vis.py:load"));
    assert!(!row(&json, "vis.py:plain").contains("annotations"), "{}", row(&json, "vis.py:plain"));
}

#[test]
fn a_java_annotation_stays_on_the_annotated_symbol() {
    let source = "class Api {\n  @Bean\n  public void bean() {}\n  public void plain() {}\n}\n";
    let json = Tree::new("java", &[("Api.java", source)]).json("--deep");
    assert!(row(&json, "Api.java:Api.bean").contains(r#""annotations":["Bean"]"#), "{}", row(&json, "Api.java:Api.bean"));
    assert!(!row(&json, "Api.java:Api.plain").contains("annotations"), "{}", row(&json, "Api.java:Api.plain"));
}
