//! A typed parameter is a receiver the body can call methods on.
//!
//! `fun use(place: Place)` declares `place` with a type, and `place.getCategory()`
//! is a call on that type. The parameter's type was parsed for its name and then
//! dropped, so the call never resolved, the method had no incoming edge, and
//! CORONER-UNUSED-002 reported it as never called.
//!
//! Run with `cargo test --features "deep parser" --test resolved_typed_params`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::Command;

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

const SOURCE: &str = "\
class Place {
    fun getCategory(): String = \"x\"
}

fun use(place: Place) {
    println(place.getCategory())
    println(place.missing())
}
";

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-typed-params-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self) -> String {
        let out = Command::new(BIN).arg("build").arg(&self.0).arg("--deep").arg("--stdout").output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

fn has_edge(json: &str, caller: &str, callee: &str, line: u32) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}","line":{line}"#);
    json.contains(&edge)
}

#[test]
fn a_call_through_a_typed_parameter_ties_to_the_method() {
    let json = Tree::new("kotlin", &[("Place.kt", SOURCE)]).json();
    assert!(has_edge(&json, "Place.kt:use", "Place.kt:Place.getCategory", 6), "{json}");
    // The parameter's type is a receiver, not a wildcard: a method the type
    // does not have stays unresolved.
    assert!(!json.contains("Place.missing"), "{json}");
}
