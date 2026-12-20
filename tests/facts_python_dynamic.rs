//! Python names reached through a string: dynamic attribute access and
//! dynamic imports.
//!
//! `getattr(obj, "name")` names a member the same way `obj.name` does; when the
//! receiver's class is known the member is tied to that class, otherwise the
//! bare name is left for the resolver. `globals()["name"]` names a module
//! binding, and `importlib.import_module("a.b")` loads a module with no import
//! statement written. A non-literal name, a missing member, or an ordinary dict
//! key is not a reference.
//!
//! Run with `cargo test --features "deep parser" --test facts_python_dynamic`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-pydynamic-{}-{name}", std::process::id()));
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

fn has_edge(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"call""#))
}

#[test]
fn getattr_on_a_known_instance_ties_the_member_to_its_class() {
    let source = "\
class Repo:
    def save(self):
        pass

class Widget:
    def draw(self):
        pass

    def run(self):
        getattr(self, \"draw\")

repo = Repo()
getattr(repo, \"save\")
";
    let json = Tree::new("getattr", &[("a.py", source)]).json();
    assert!(has_edge(&json, "a.py:Widget.run", "a.py:Widget.draw"), "{json}");
    assert!(has_edge(&json, "a.py:<module>", "a.py:Repo.save"), "{json}");
}

#[test]
fn module_lookups_and_dynamic_imports_are_references() {
    let source = "\
def alpha():
    pass

globals()[\"alpha\"]
locals()[\"alpha\"]
vars(mod)[\"alpha\"]

importlib.import_module(\"pkg.mod\")
";
    let json = Tree::new("module", &[("a.py", source), ("pkg/mod.py", "VALUE = 1\n")]).json();
    assert!(has_edge(&json, "a.py:<module>", "a.py:alpha"), "{json}");
    assert!(json.contains(r#""module":"pkg.mod""#), "{json}");
    assert!(json.contains(r#""target":"pkg/mod.py""#), "{json}");
}

#[test]
fn non_literals_missing_members_and_dict_keys_stay_unbound() {
    let source = "\
def target():
    pass

def other():
    pass

name = \"target\"
getattr(other, name)
getattr(other, \"missing\")
table = {\"target\": 1}
print(\"target\")
";
    let json = Tree::new("negative", &[("a.py", source)]).json();
    assert!(!has_edge(&json, "a.py:<module>", "a.py:target"), "{json}");
    assert!(!has_edge(&json, "a.py:other", "a.py:target"), "{json}");
}
