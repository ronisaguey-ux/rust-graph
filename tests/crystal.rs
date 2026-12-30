//! Crystal facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows one reader writes for `body`.
fn build(file: &str, body: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-crystal-{}-{file}{reader}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join(file), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{reader} ends with {}", out.status);
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    let rows = ["\"id\":", "\"module\":", "\"caller\":", "\"events\":"];
    let kept: Vec<&str> = graph.lines().filter(|line| rows.iter().any(|row| line.contains(row))).collect();
    kept.join("\n")
}

fn readers() -> &'static [&'static str] {
    if cfg!(all(feature = "deep", feature = "parser")) { &["--lexer", "--deep"] } else { &["--lexer"] }
}

/// The record of `body`, which is the same from every reader.
#[track_caller]
fn record(file: &str, body: &str) -> String {
    let mut records: Vec<String> = readers().iter().map(|reader| build(file, body, reader)).collect();
    assert!(records.windows(2).all(|pair| pair[0] == pair[1]), "the readers differ:\n{}", records.join("\n\n"));
    records.swap_remove(0)
}

#[track_caller]
fn holds(record: &str, facts: &[&str]) {
    for fact in facts {
        assert!(record.contains(fact), "no {fact} in:\n{record}");
    }
}

#[test]
fn a_type_holds_its_methods_and_a_library_its_functions() {
    let body = r##"require "./shapes/base"
module Shapes
  class Circle(T) < Base::Round(T)
    include Comparable(T)
    getter radius : Float64
    PI = pi(3)
    def initialize(@radius : Float64, name = label(1))
      @name = name
    end
    def self.unit : Circle
      new(1.0)
    end
    def area(to scale) : Float64
      scale * @radius
    end
    private abstract def edges(n : Int32) : Array(Int32)
  end
  enum Color
    Red
    Green = 2
  end
  lib LibC
    fun getch = _getch(x : Int32) : Int32
    fun strlen(s : UInt8*) : Int32
  end
  macro define(name)
    def get_{{name.id}}(x)
      make(x)
    end
  end
end
"##;
    holds(&record("shapes.cr", body), &[
        r#""name":"Shapes","owner":"","file":"shapes.cr","line":2,"end_line":31,"kind":"class""#,
        r#""name":"Circle","owner":"","file":"shapes.cr","line":3,"end_line":17,"kind":"class","lang":"CR","params":[],"bases":["Round","Comparable"]"#,
        r#""name":"initialize","owner":"Circle","file":"shapes.cr","line":7,"end_line":9,"kind":"function","lang":"CR","params":["radius","name"]"#,
        r#""name":"unit","owner":"Circle","file":"shapes.cr","line":10"#,
        r#""name":"area","owner":"Circle","file":"shapes.cr","line":13,"end_line":15,"kind":"function","lang":"CR","params":["scale"]"#,
        r#""name":"edges","owner":"Circle","file":"shapes.cr","line":16,"end_line":16"#,
        r#""name":"getch","owner":"LibC","file":"shapes.cr","line":23"#,
        r#""name":"define","owner":"Shapes","file":"shapes.cr","line":26,"end_line":30"#,
        r#""name":"get_{{name}}","owner":"","file":"shapes.cr","line":27,"end_line":29"#,
        r#""module":"./shapes/base","name":"","alias":"base","star":true"#,
        r#"["a",7,["self.radius"],["n","radius"],0],["a",7,["name"],["c",0,0,[0]],1],["a",8,["self.name"],["n","name"],0]"#,
        r#""callee":"shapes.cr:Circle.initialize","line":11,"#,
    ]);
}

#[test]
fn a_bare_name_is_a_call_until_the_method_names_it() {
    let body = r##"def run(a)
  b = helper
  b.size
  c.size
  a.empty?
  puts b, other
  self.go
  File.open(a)
  Foo::Bar.new(b).start
  @x = a
  @x.y
  d, @e = a, b
  a[i] = b
  a.w = b
  a ||= b
  a = b = 3
  a && b = 4
  _ = a
end
helper
"##;
    holds(&record("names.cr", body), &[
        r#"["a",2,["b"],["c",0,0,[]],0],["x",3,["n","b.size"]],["x",4,["c",2,["c",1,0,[]],[]]],["x",5,["c",3,["n","a"],[]]]"#,
        r#"["x",6,["c",4,0,[["n","b"],["c",5,0,[]]]]],["x",7,["c",6,["n","self"],[]]]"#,
        r#"["a",10,["self.x"],["n","a"],0],["x",11,["n","self.x.y"]],["a",12,["d","self.e"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["a",13,["a"],["n","b"],1],["a",14,["a.w"],["n","b"],0],["a",15,["a"],["n","b"],1]"#,
        r#"["a",17,["b"],0,0],["x",17,["m",[["n","a"],["n","b"]]]]"#,
        r#"{"symbol":"names.cr:<module>","events":[["x",20,["n","helper"]]]"#,
    ]);
}

#[test]
fn a_block_is_an_argument_or_a_branch() {
    let body = r##"def run(xs)
  xs.each do |x|
    p x
    q(x)
  end
  xs.map { |x| x.size }
  xs.map &.size
  xs.select(&.empty?).sum { |x| y(x) }
  loop { stop }
  p xs.map do |x|
    x
  end
  f = ->(z : Int32) { z + 1 }
  g = ->(z : Int32) do
    h(z)
    k(z)
  end
  yield xs
  with xs yield 1
  return f, g if xs
end
"##;
    holds(&record("blocks.cr", body), &[
        r#"["x",2,["c",0,["n","xs"],[]]],["b"],["a",2,["x"],["n","xs"],0],["x",3,["c",1,0,[["n","x"]]]],["x",4,["c",2,0,[["n","x"]]]],["j"]"#,
        r#"["x",6,["c",3,["n","xs"],[["n","x.size"]]]],["x",7,["c",4,["n","xs"],[["c",5,0,[]]]]]"#,
        r#"["x",10,["c",12,0,[["n","xs.map"],["n","x"]]]],["a",13,["f"],["n","z"],0]"#,
        r#"["x",18,["n","xs"]],["x",19,["n","xs"]],["x",20,["n","xs"]],["b"],["r",20,["m",[["n","f"],["n","g"]]]],["j"]"#,
        r#"{"symbol":"blocks.cr:<anonymous>@14","events":[["x",15,["c",0,0,[["n","z"]]]],["x",16,["c",1,0,[["n","z"]]]]]"#,
    ]);
}

#[test]
fn each_arm_is_a_branch() {
    let body = r##"def run(a)
  x = if a then 1 else b(a) end
  y = a ? c(1) : d(2)
  z = a if a > 1
  case t = g(a)
  when Int32, h(1) then i
  when .zero?
    j(a)
  else
    k
  end
  while a < l(1)
    a += 1
  end
  begin
    m(a)
  rescue ex : IO::Error | Other
    n(ex)
  else
    o(1)
  ensure
    q(1)
  end
  r(1) rescue s(2)
  u unless a
rescue e
  v(e)
end
"##;
    holds(&record("control.cr", body), &[
        r#"["b"],["x",2,["n","a"]],["b"],["e"],["f"],["j"],["a",2,["x"],["c",0,0,[["n","a"]]],0]"#,
        r#"["a",3,["y"],["m",[["n","a"],["c",1,0,[0]],["c",2,0,[0]]]],0],["x",4,["n","a"]],["b"],["a",4,["z"],["n","a"],0],["j"]"#,
        r#"["b"],["x",6,["c",5,0,[]]],["e"],["x",7,["c",6,0,[]]],["x",8,["c",7,0,[["n","a"]]]],["e"],["f"],["x",10,["c",8,0,[]]],["j"]"#,
        r#"["e"],["a",17,["ex"],0,0],["x",18,["c",11,0,[["n","ex"]]]],["e"],["f"],["x",20,["c",12,0,[0]]],["e"],["x",22,["c",13,0,[0]]],["j"]"#,
        r#"["e"],["a",26,["e"],0,0],["x",27,["c",17,0,[["n","e"]]]],["j"]"#,
    ]);
}

#[test]
fn a_string_hands_out_its_code() {
    let body = r##"def run(a)
  x = "a#{b(a)}c #{"d#{a}"}"
  y = <<-ONE + f(1)
    #{g(a)} "quoted
    ONE
  z = `ls #{a}` + %w(a b).join(",") + 'c'
  /a#{h(1)}/.match(a)
  {name: a, "key": k(1), 1 => a}
  t = {a => b(1)} of String => Array(Int32)
  "%s" % a
end
"##;
    holds(&record("strings.cr", body), &[
        r#"["a",2,["x"],["m",[["c",0,0,[["n","a"]]],["n","a"]]],0],["a",3,["y"],["m",[["c",1,0,[0]],["c",2,0,[["n","a"]]]]],0]"#,
        r#"["a",6,["z"],["m",[["n","a"],["c",3,0,[0]]]],0],["x",7,["c",5,["c",4,0,[0]],[["n","a"]]]]"#,
        r#"["x",8,["m",[["n","a"],["c",6,0,[0]]]]],["a",9,["t"],["m",[["n","a"],["c",7,0,[0]]]],0],["x",10,["n","a"]]"#,
    ]);
}

#[test]
fn a_macro_tag_chooses_among_statements() {
    let body = r##"{% if flag?(:win32) %}
  def run(a)
    p a
  end
{% else %}
  def run
  end
{% end %}
macro each_of(names)
  {% for name in names %}
    def {{name.id}}=(value)
      set({{name}}, value)
    end
  {% end %}
end
def pick(a)
  x = {% if flag?(:a) %} one(a) {% else %} two(a) {% end %}
  {% unless flag?(:b) %}
    three(a)
  {% end %}
end
{% skip_file unless flag?(:c) %}
"##;
    holds(&record("macros.cr", body), &[
        r#""name":"run","owner":"","file":"macros.cr","line":2,"end_line":4"#,
        r#""name":"{{name}}","owner":"","file":"macros.cr","line":11,"end_line":13,"kind":"function","lang":"CR","params":["value"]"#,
        r#"["x",1,["c",0,0,[0]]],["b"],["e"],["f"],["j"],["x",22,["c",1,0,[0]]],["b"],["x",22,["c",2,0,[]]],["j"]"#,
        r#"["a",17,["x"],["m",[["c",1,0,[["n","a"]]],["c",2,0,[["n","a"]]]]],0],["x",18,["c",3,0,[0]]],["b"],["x",19,["c",4,0,[["n","a"]]]],["j"]"#,
    ]);
}

/// `def f(x : A) : B` defines `f` and no `B`.
#[test]
fn a_return_type_is_no_symbol() {
    let graph = record("returns.cr", "def f(x : A = g(1)) : Array(B)\n  x\nend\ndef self.h : Path?\nend\n");
    assert_eq!(graph.matches("\"id\":").count(), 2, "{graph}");
    holds(&graph, &[r#""name":"f""#, r#""name":"h""#, r#"["a",1,["x"],["c",0,0,[0]],1]"#]);
}

/// Nesting without end is cut off, not followed.
#[test]
fn deep_nesting_does_not_run_out_of_stack() {
    for part in ["(", "[", "f { ", "@[", "::", "a_{{b}}", "x = ", "if a\n", "{% if a %}", "\"#{", "->(x : ", "a ? "] {
        for reader in readers() {
            build("deep.cr", &part.repeat(20_000), reader);
        }
    }
}

#[test]
fn extend_adds_mixin_bases_except_self() {
    let body = r##"module Mixins
  module ClassMethods
    def build : Int32
      1
    end
  end
  module Helper
    extend self
    def ping : Int32
      2
    end
  end
  class Service
    extend ClassMethods
    extend Enumerable({String, String})
    DATA = {1, 2, [3, 4], {5 => 6}}
  end
end
"##;
    let graph = record("mixins.cr", body);
    holds(&graph, &[
        r#""name":"Service","owner":"","file":"mixins.cr","line":13,"end_line":17,"kind":"class","lang":"CR","params":[],"bases":["ClassMethods","Enumerable"]"#,
    ]);
    assert!(
        !graph.contains(r#""name":"Helper","owner":"","file":"mixins.cr","line":7,"end_line":12,"kind":"class","lang":"CR","params":[],"bases":["self"]"#),
        "extend self should not add self as a base:
{graph}"
    );
}
