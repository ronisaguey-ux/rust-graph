//! A Python property is three declarations behind one attribute name.
//!
//! Reading `obj.x` names the getter, assigning names the setter, and `del`
//! names the deleter; `cached_property` is a getter too. The class itself holds
//! the descriptor, so `Klass.x` is the same read. An ordinary attribute of an
//! unknown type, a dict key and a local variable are not property references.
//!
//! Run with `cargo test --features "deep parser" --test facts_python_properties`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-pyproperties-{}-{name}", std::process::id()));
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

fn accessor_id(json: &str, annotation: &str) -> String {
    let needle = format!(r#""annotations":["{annotation}"]"#);
    let line = json.lines().find(|line| line.contains(&needle)).unwrap_or_else(|| panic!("no {annotation}\n{json}"));
    let start = line.find(r#""id":""#).expect("an id") + 6;
    let rest = &line[start..];
    rest[..rest.find('"').unwrap()].to_string()
}

fn has_edge(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""strategy":"property""#))
}

#[test]
fn property_reads_writes_and_deletes_name_their_accessors() {
    let source = "\
class Widget:
    def __init__(self):
        self._x = 0

    @property
    def x(self):
        return self._x

    @x.setter
    def x(self, value):
        self._x = value

    @x.deleter
    def x(self):
        del self._x

    @functools.cached_property
    def cached(self):
        return 1

    def use(self):
        value = self.x
        self.x = value
        del self.x
        return self.cached

Widget.x
";
    let json = Tree::new("accessors", &[("a.py", source)]).json();
    let getter = accessor_id(&json, "property");
    let setter = accessor_id(&json, "x.setter");
    let deleter = accessor_id(&json, "x.deleter");
    let cached = accessor_id(&json, "functools.cached_property");
    assert!(has_edge(&json, "a.py:Widget.use", &getter), "{json}");
    assert!(has_edge(&json, "a.py:Widget.use", &setter), "{json}");
    assert!(has_edge(&json, "a.py:Widget.use", &deleter), "{json}");
    assert!(has_edge(&json, "a.py:Widget.use", &cached), "{json}");
    // The class-level access reads the same descriptor.
    assert!(has_edge(&json, "a.py:<module>", &getter), "{json}");
}

#[test]
fn ordinary_attributes_dict_keys_and_locals_are_not_properties() {
    let source = "\
class Widget:
    @property
    def x(self):
        return 1

obj = object()
obj.notAProperty
d = {\"x\": 1}
x = 1
print(x)
";
    let json = Tree::new("negative", &[("a.py", source)]).json();
    let getter = accessor_id(&json, "property");
    assert!(!json.contains(&format!(r#""callee":"{getter}""#)), "{json}");
}
