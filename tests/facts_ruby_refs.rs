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

fn has_symbol(json: &str, id: &str) -> bool {
    json.contains(&format!(r#""id":"{id}""#))
}

#[test]
fn metaprogramming_declares_the_members_it_names() {
    let source = "\
module M
  def self.f
  end
  def g
  end
  module_function :g
end

class C
  define_method(:foo) { 1 }
  define_method(name) { 2 }
  def_delegators :@x, :a, :b
  delegate :bar, to: :baz
  def old_name
  end
  alias_method :new_name, :old_name
end

S = Struct.new(:x, :y)

M.f
M.g
M.missing
\"def foo\"
";
    let json = Tree::new("meta", &[("a.rb", source)]).json();
    let ids: Vec<&str> = json.split("\"id\":\"").skip(1).map(|part| part.split('"').next().unwrap_or("")).collect();
    for id in ["a.rb:M.f", "a.rb:C.foo", "a.rb:C.a", "a.rb:C.b", "a.rb:C.bar", "a.rb:C.new_name", "a.rb:S.x", "a.rb:S.y"] {
        assert!(has_symbol(&json, id), "{id} not declared: {ids:?}");
    }
    assert!(has_edge(&json, "a.rb:M", "a.rb:M.f"), "M.f does not reference the module method: {json}");
    assert!(has_edge(&json, "a.rb:M", "a.rb:M.g"), "module_function does not expose M.g: {json}");
    assert!(has_edge(&json, "a.rb:C", "a.rb:C.old_name"), "alias_method does not reference old_name: {json}");
    // A variable name and a string are not declarations, and a missing member is not an edge.
    assert!(!has_symbol(&json, "a.rb:C.name"), "a variable define_method invented a symbol: {json}");
    assert!(!has_symbol(&json, "a.rb:foo@"), "a string invented a symbol: {json}");
    assert!(!has_edge(&json, "a.rb:<module>", "a.rb:M.missing"), "a missing method got an edge: {json}");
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
