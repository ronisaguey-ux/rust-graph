//! Ruby accessors, mixins and symbol-to-proc references.
//!
//! `attr_reader :a` declares `A.a`, `attr_writer :a` declares `A.a=`, and a
//! member read/write on a known receiver references them. `include M` makes M's
//! instance methods reachable through the class's bases. `&:sym` and
//! `&method(:foo)` reference the method they turn into a proc.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-rubyre-{}-{name}", std::process::id()));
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
fn attr_accessors_declare_and_receive_their_references() {
    let source = "class Widget
  attr_reader :name
  attr_writer :size
  attr_accessor :color

  def run
    self.name
    self.size = 1
    self.color
    self.zzz
  end
end

obj = Widget.new
obj.name
obj.zzz
";
    let json = Tree::new("attr", &[("a.rb", source)]).json();
    for callee in ["a.rb:Widget.name", "a.rb:Widget.size=", "a.rb:Widget.color"] {
        assert!(has_edge(&json, "a.rb:Widget.run", callee), "{callee} not referenced: {json}");
    }
    assert!(has_edge(&json, "a.rb:<module>", "a.rb:Widget.name"), "a typed receiver did not reference the reader: {json}");
    assert!(!has_edge(&json, "a.rb:Widget.run", "a.rb:Widget.zzz"), "an unknown member was referenced: {json}");
}

#[test]
fn mixins_and_symbol_procs_reference_their_methods() {
    let source = "module Helpers
  def helper
  end
end

module Ghost
  def ghost
  end
end

class Uses
  include Helpers
  extend Helpers

  def go
    helper
    [1].each { |x| helper(x) }
    [1].map(&:helper)
    [1].map(&method(:helper))
    ghost
  end
end

note = \"include Ghost\"
include Missing
";
    let json = Tree::new("mixins", &[("a.rb", source)]).json();
    assert!(has_edge(&json, "a.rb:Uses", "a.rb:Helpers"), "the mixin module is not referenced: {json}");
    assert!(has_edge(&json, "a.rb:Uses.go", "a.rb:Helpers.helper"), "the included method is not reachable: {json}");
    assert!(!has_edge(&json, "a.rb:Uses.go", "a.rb:Ghost.ghost"), "a string was read as a mixin: {json}");
    assert!(!json.contains(r#""callee":"a.rb:Missing""#), "an undefined constant was invented: {json}");
}
