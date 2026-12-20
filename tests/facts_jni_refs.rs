//! A JNI name is the link between two languages.
//!
//! The JVM looks up `Java_com_x_Y_foo` for `native void foo()` in `com.x.Y`:
//! the name is derived, so neither side has a textual caller. The export is an
//! entry point whether or not the Java side is in the tree (the JVM loads it by
//! name), and when exactly one declaration carries the decoded owner and name
//! it is referenced from the export so it is not read as dead.
//!
//! Run with `cargo test --features "deep parser" --test facts_jni_refs`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-jni-{}-{name}", std::process::id()));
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

/// One edge row with this caller, callee and kind.
fn edge(json: &str, caller: &str, callee: &str, kind: &str) -> bool {
    let caller = format!("\"caller\":\"{caller}\"");
    let callee = format!("\"callee\":\"{callee}\"");
    let kind = format!("\"kind\":\"{kind}\"");
    json.lines().any(|line| line.contains(&caller) && line.contains(&callee) && line.contains(&kind))
}

#[test]
fn a_jni_export_is_an_entry_point_and_references_its_java_declaration() {
    let json = Tree::new(
        "link",
        &[
            ("native.c", "int Java_com_x_Y_foo(void) { return 0; }\n"),
            ("Y.java", "class Y {\n  native void foo();\n  void bar() {}\n}\n"),
        ],
    )
    .json();
    assert!(edge(&json, "native.c:<module>", "native.c:Java_com_x_Y_foo", "include"), "{json}");
    assert!(edge(&json, "native.c:Java_com_x_Y_foo", "Y.java:Y.foo", "jni"), "{json}");
    // A sibling with another name is not the declaration the export implements.
    assert!(!edge(&json, "native.c:Java_com_x_Y_foo", "Y.java:Y.bar", "jni"), "{json}");
}

#[test]
fn an_export_without_a_declaration_is_still_an_entry_point() {
    let json = Tree::new(
        "missing",
        &[
            ("native.c", "int Java_com_x_Y_missing(void) { return 0; }\n"),
            ("Y.java", "class Y {\n  native void foo();\n}\n"),
        ],
    )
    .json();
    assert!(edge(&json, "native.c:<module>", "native.c:Java_com_x_Y_missing", "include"), "{json}");
    // No declaration matches: nothing is invented as its target.
    assert!(!json.contains("\"kind\":\"jni\""), "{json}");
}

#[test]
fn an_overload_set_is_not_guessed() {
    let json = Tree::new(
        "overload",
        &[
            // The long form names `foo`, but which `foo` the signature picks
            // is not a fact this record can read.
            ("native.c", "int Java_com_x_Y_foo__I(void) { return 0; }\n"),
            ("Y.java", "class Y {\n  native void foo();\n  native void foo(int x);\n}\n"),
        ],
    )
    .json();
    assert!(edge(&json, "native.c:<module>", "native.c:Java_com_x_Y_foo__I", "include"), "{json}");
    assert!(!json.contains("\"kind\":\"jni\""), "{json}");
}

#[test]
fn escapes_decode_and_a_comment_is_not_an_export() {
    let json = Tree::new(
        "escape",
        &[
            (
                "native.c",
                "/* int Java_com_x_Y_foo(void) {} */\nint Java_com_x_Y_foo_1bar(void) { return 0; }\n",
            ),
            ("Y.java", "class Y {\n  native void foo_bar();\n}\n"),
        ],
    )
    .json();
    // `_1` is a literal underscore in the method name.
    assert!(edge(&json, "native.c:Java_com_x_Y_foo_1bar", "Y.java:Y.foo_bar", "jni"), "{json}");
    // The name in a comment is not a symbol, so it has no export edge.
    assert!(!json.contains("native.c:Java_com_x_Y_foo\""), "{json}");
}
