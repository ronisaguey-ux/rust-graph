//! Ruby facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows one reader writes for `body`.
fn build(file: &str, body: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-ruby-{}-{file}{reader}", std::process::id()));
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
fn a_type_holds_its_methods_and_what_its_calls_declare() {
    let body = r##"require "json"
require_relative "shapes/base"
module Shapes
  class Circle < Base::Round
    include Comparable
    attr_reader :radius
    attr_accessor :name
    PI = pi(3)
    def initialize(radius, name = label(1), *rest, unit:, scale: 2, **opts, &block)
      @radius = radius
    end
    def self.unit
      new(1.0)
    end
    def area = scale * @radius
    def []=(key, value)
      raise Missing, "no" unless key
    end
    def size=(value)
      self.name = value
    end
    class << self
      def build; end
    end
    private def edges(n) end
    alias_method :surface, :area
    alias border edges
  end
  class Missing < StandardError; end
  Point = Struct.new(:x, :y) do
    def norm
      x + y
    end
  end
end
"##;
    holds(&record("shapes.rb", body), &[
        r#""name":"Shapes","owner":"","file":"shapes.rb","line":3,"end_line":35,"kind":"class""#,
        r#""name":"Circle","owner":"","file":"shapes.rb","line":4,"end_line":28,"kind":"class","lang":"RB","params":[],"bases":["Round","Comparable"]"#,
        r#""name":"radius","owner":"Circle","file":"shapes.rb","line":6,"end_line":6,"kind":"function""#,
        r#""name":"name=","owner":"Circle","file":"shapes.rb","line":7,"end_line":7,"kind":"function""#,
        r#""name":"name","owner":"Circle","file":"shapes.rb","line":7,"end_line":7,"kind":"function""#,
        r#""name":"initialize","owner":"Circle","file":"shapes.rb","line":9,"end_line":11,"kind":"function","lang":"RB","params":["radius","name","rest","unit","scale","opts","block"]"#,
        r#""name":"unit","owner":"Circle","file":"shapes.rb","line":12,"end_line":14,"kind":"function""#,
        r#""name":"area","owner":"Circle","file":"shapes.rb","line":15,"end_line":15,"kind":"function""#,
        r#""name":"[]=","owner":"Circle","file":"shapes.rb","line":16,"end_line":18,"kind":"function""#,
        r#""name":"size=","owner":"Circle","file":"shapes.rb","line":19,"end_line":21,"kind":"function""#,
        r#""name":"build","owner":"Circle","file":"shapes.rb","line":23,"end_line":23,"kind":"function""#,
        r#""name":"edges","owner":"Circle","file":"shapes.rb","line":25,"end_line":25,"kind":"function""#,
        r#""name":"surface","owner":"Circle","file":"shapes.rb","line":26,"end_line":26,"kind":"function""#,
        r#""name":"border","owner":"Circle","file":"shapes.rb","line":27,"end_line":27,"kind":"function""#,
        r#""name":"Point","owner":"","file":"shapes.rb","line":30,"end_line":34,"kind":"class","lang":"RB","params":[],"bases":["Struct"]"#,
        r#""name":"x","owner":"Point","file":"shapes.rb","line":30,"end_line":30,"kind":"function""#,
        r#""name":"norm","owner":"Point","file":"shapes.rb","line":31,"end_line":33,"kind":"function""#,
        r#""module":"shapes/base","name":"","alias":"base","star":true"#,
        r#""caller":"shapes.rb:Circle","callee":"shapes.rb:Circle.area","line":26,"#,
        r#""caller":"shapes.rb:Circle","callee":"shapes.rb:Circle.edges","line":27,"#,
        r#""caller":"shapes.rb:Circle.unit","callee":"shapes.rb:Circle.initialize","line":13,"#,
        r#""caller":"shapes.rb:Circle.[]=","callee":"shapes.rb:Missing","line":17,"#,
        r#""caller":"shapes.rb:Circle.size=","callee":"shapes.rb:Circle.name=","line":20,"#,
        r#""caller":"shapes.rb:Point.norm","callee":"shapes.rb:Point.y","line":32,"#,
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
  d, @e, *f = a, b
  a[i] = b
  a.w = b
  a ||= b
  a = b = 3
  b = 4 if a and c
  a&.k(b)
  g.(a)
  _ = a
  h a do |z| p z end
end
helper
"##;
    holds(&record("names.rb", body), &[
        r#"["a",2,["b"],["c",0,0,[]],0],["x",3,["c",1,["n","b"],[]]],["x",4,["c",3,["c",2,0,[]],[]]],["x",5,["c",4,["n","a"],[]]]"#,
        r#"["x",6,["c",5,0,[["n","b"],["c",6,0,[]]]]],["x",7,["c",7,["n","self"],[]]]"#,
        r#"["a",10,["self.x"],["n","a"],0],["x",11,["c",11,["n","self.x"],[]]],["a",12,["d","self.e","f"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["a",13,["a"],["n","b"],1],["a",14,["a.w"],["n","b"],0],["a",15,["a"],["n","b"],1]"#,
        r#"["x",17,["m",[["n","a"],["c",13,0,[]]]]],["b"],["a",17,["b"],0,0],["j"]"#,
        r#"["x",18,["c",14,["n","a"],[["n","b"]]]],["x",19,["c",16,["c",15,0,[]],[["n","a"]]]]"#,
        r#"["x",21,["c",17,0,[["n","a"],["c",18,0,[["n","z"]]]]]]"#,
        r#"{"symbol":"names.rb:<module>","events":[["x",23,["c",0,0,[]]]]"#,
    ]);
}

#[test]
fn a_block_is_an_argument_or_a_branch() {
    let body = r##"def run(xs)
  xs.each do |x, (y, *w), k: 1|
    p x
    q(y)
  end
  xs.map { |x| x.size }
  xs.map(&:size).select { _1 }
  loop { stop }
  f = ->(z, y = 1) { z + 1 }
  g = -> z do
    h(z)
    k(z)
  end
  yield xs
  for i in xs do p i end
  return f, g if xs
end
"##;
    holds(&record("blocks.rb", body), &[
        r#"["x",2,["c",0,["n","xs"],[]]],["b"],["a",2,["x","y","w","k"],["n","xs"],0],["x",3,["c",1,0,[["n","x"]]]],["x",4,["c",2,0,[["n","y"]]]],["j"]"#,
        r#"["x",6,["c",3,["n","xs"],[["c",4,["n","x"],[]]]]],["x",7,["c",6,["c",5,["n","xs"],[0]],[["n","_1"]]]]"#,
        r#"["a",9,["f"],["n","z"],0],["a",10,["g"],0,0],["x",14,["n","xs"]]"#,
        r#"["a",15,["i"],["n","xs"],0],["b"],["x",15,["c",9,0,[["n","i"]]]],["j"]"#,
        r#"{"symbol":"blocks.rb:<anonymous>@10","events":[["x",11,["c",0,0,[["n","z"]]]],["x",12,["c",1,0,[["n","z"]]]]]"#,
    ]);
}

#[test]
fn each_arm_is_a_branch() {
    let body = r##"def run(a)
  x = if a then 1 else b(a) end
  y = a ? c(1) : d(2)
  unless a
    f(1)
  end
  case t = g(a)
  when Integer, h(1) then i
  else
    k
  end
  case a
  in {name:, age: Integer => age} if name
    p name, age
  in [first, *rest]
    p first, rest
  in ^t
    p t
  end
  while a < l(1) do a += 1 end
  begin
    m(a)
  rescue IOError, Other => ex
    n(ex)
    retry
  else
    o(1)
  ensure
    q(1)
  end
  r(1) rescue s(2)
rescue => e
  v(e)
end
"##;
    holds(&record("control.rb", body), &[
        r#"["b"],["x",2,["n","a"]],["b"],["e"],["f"],["j"],["a",2,["x"],["c",0,0,[["n","a"]]],0]"#,
        r#"["x",4,["n","a"]],["b"],["x",5,["c",3,0,[0]]],["j"]"#,
        r#"["x",8,["m",[["n","Integer"],["c",5,0,[0]]]]],["b"],["x",8,["c",6,0,[]]],["e"],["f"],["x",10,["c",7,0,[]]],["j"]"#,
        r#"["a",13,["name","age"],0,0],["x",13,["n","name"]],["b"],["x",14,["c",8,0,[["n","name"],["n","age"]]]],["e"]"#,
        r#"["a",15,["first","rest"],0,0],["x",16,["c",9,0,[["n","first"],["n","rest"]]]],["e"],["x",18,["c",10,0,[["n","t"]]]],["j"]"#,
        r#"["a",23,["ex"],0,0],["x",24,["c",13,0,[["n","ex"]]]],["e"],["f"],["x",27,["c",14,0,[0]]],["e"],["x",29,["c",15,0,[0]]],["j"]"#,
        r#"["e"],["a",32,["e"],0,0],["x",33,["c",18,0,[["n","e"]]]],["j"]"#,
    ]);
}

#[test]
fn a_string_hands_out_its_code() {
    let body = r##"def run(a)
  x = "a#{b(a)}c #{"d#{a}"}"
  y = <<~ONE + f(1)
    #{g(a)} "quoted
  ONE
  z = `ls #{a}` + %w(a b).join(",") + 'c'
  /a#{h(1)}/.match(a)
  t = {name: a, "key": k(1), 1 => a, a:}
  "%s" % a
  p <<~'TWO', a
    #{no(a)}
  TWO
  execute <<~SQL, [b(1)]
    select #{c(2)}
  SQL
end
"##;
    holds(&record("strings.rb", body), &[
        r#"["a",2,["x"],["m",[["c",0,0,[["n","a"]]],["n","a"]]],0],["a",3,["y"],["m",[["c",1,0,[0]],["c",2,0,[["n","a"]]]]],0]"#,
        r#"["a",6,["z"],["m",[["n","a"],["c",3,0,[0]]]],0],["x",7,["c",5,["c",4,0,[0]],[["n","a"]]]]"#,
        r#"["a",8,["t"],["m",[["n","a"],["c",6,0,[0]]]],0],["x",9,["n","a"]],["x",10,["c",7,0,[0,["n","a"]]]]"#,
        r#"["x",13,["c",8,0,[0,["m",[["c",9,0,[0]],["c",10,0,[0]]]]]]]"#,
    ]);
}

/// `self` receives a bare name, so it reaches the type's own methods, those it
/// is built on and those built on it, and no other type.
#[test]
fn a_bare_call_stays_within_the_types_of_self() {
    let graph = record("reach.rb", "module Walks\n  def go\n    step\n    stop\n  end\nend\nclass Dog\n  include Walks\n  def step; end\nend\nclass Bus\n  def stop; end\nend\n");
    holds(&graph, &[r#""caller":"reach.rb:Walks.go","callee":"reach.rb:Dog.step""#]);
    assert!(!graph.contains(r#""callee":"reach.rb:Bus.stop","line":4"#), "{graph}");
}

/// Nesting without end is cut off, not followed.
#[test]
fn deep_nesting_does_not_run_out_of_stack() {
    for part in ["(", "[", "f { ", "{a: ", "if a\n", "class A\n", "x = ", "\"#{", "-> (a) { ", "a ? ", "not ", "case a\nin [", "<<~A\n"] {
        for reader in readers() {
            build("deep.rb", &part.repeat(20_000), reader);
        }
    }
}

/// Multi-argument `include`, `prepend`, and `extend` all contribute deduplicated
/// bases, and `autoload :Const, "path"` records a named module import.
#[test]
fn mixins_and_autoload_record_bases_and_imports() {
    let body = r##"autoload :Arel, "arel"
autoload "ConnectionAdapters", "active_record/connection_adapters"
module M1; def m1; end; end
module M2; def m2; end; end
module M3; def m3; end; end
module M4; def m4; end; end
class Demo
  include M1, M2
  prepend M3
  extend M4
  extend M1
  def run
    m1
    m2
    m3
    m4
  end
end
"##;
    holds(&record("mixins_autoload.rb", body), &[
        r#""module":"arel","name":"Arel","alias":"Arel","star":false"#,
        r#""module":"active_record/connection_adapters","name":"ConnectionAdapters","alias":"ConnectionAdapters","star":false"#,
        r#""name":"Demo","owner":"","file":"mixins_autoload.rb","line":7,"end_line":18,"kind":"class","lang":"RB","params":[],"bases":["M1","M2","M3","M4"]"#,
        r#""caller":"mixins_autoload.rb:Demo.run","callee":"mixins_autoload.rb:M1.m1""#,
        r#""caller":"mixins_autoload.rb:Demo.run","callee":"mixins_autoload.rb:M2.m2""#,
        r#""caller":"mixins_autoload.rb:Demo.run","callee":"mixins_autoload.rb:M3.m3""#,
        r#""caller":"mixins_autoload.rb:Demo.run","callee":"mixins_autoload.rb:M4.m4""#,
    ]);
}

/// `extend self` and `include self` add no basis: a module does not mix itself in.
#[test]
fn self_mixins_are_not_bases() {
    let body = r#"module Utils
  extend self
  include self
  prepend self
  def help; end
end
"#;
    let json = record("self_mixin.rb", body);
    holds(&json, &[
        r#""name":"Utils","owner":"","file":"self_mixin.rb","line":1,"end_line":6,"kind":"class","lang":"RB","params":[]"#,
    ]);
    assert!(!json.contains(r#""bases""#), "self was recorded as a base: {json}");
}

/// Class/module attribute macros (`cattr_*`, `mattr_*`, `thread_*`, `class_attribute`)
/// declare their getters and setters without turning keyword options into methods,
/// `public_method`/`instance_method` reference declared methods, and top-level
/// `module_function` records a bare method name.
#[test]
fn class_and_module_attributes_and_reflection_methods() {
    let body = r#"def top_helper; 1; end
module_function :top_helper

module Config
  mattr_reader :version, default: "1.0"
  mattr_writer :env
  mattr_accessor :debug, default: false
  thread_mattr_accessor :request_id
end

class Service
  cattr_reader :host
  cattr_writer :port
  cattr_accessor :retries, default: 3
  thread_cattr_reader :current_user
  class_attribute :timeout, instance_writer: false

  def ping
    self.timeout = 5
    public_method(:host)
    Service.instance_method(:retries)
  end
end
"#;
    let json = record("attrs_reflect.rb", body);
    holds(&json, &[
        r#""id":"attrs_reflect.rb:Config.version""#,
        r#""id":"attrs_reflect.rb:Config.env=""#,
        r#""id":"attrs_reflect.rb:Config.debug""#,
        r#""id":"attrs_reflect.rb:Config.debug=""#,
        r#""id":"attrs_reflect.rb:Config.request_id""#,
        r#""id":"attrs_reflect.rb:Config.request_id=""#,
        r#""id":"attrs_reflect.rb:Service.host""#,
        r#""id":"attrs_reflect.rb:Service.port=""#,
        r#""id":"attrs_reflect.rb:Service.retries""#,
        r#""id":"attrs_reflect.rb:Service.retries=""#,
        r#""id":"attrs_reflect.rb:Service.current_user""#,
        r#""id":"attrs_reflect.rb:Service.timeout""#,
        r#""id":"attrs_reflect.rb:Service.timeout=""#,
        r#""caller":"attrs_reflect.rb:Service.ping","callee":"attrs_reflect.rb:Service.timeout=""#,
        r#""caller":"attrs_reflect.rb:Service.ping","callee":"attrs_reflect.rb:Service.host""#,
        r#""caller":"attrs_reflect.rb:Service.ping","callee":"attrs_reflect.rb:Service.retries""#,
        r#""caller":"attrs_reflect.rb:<module>","callee":"attrs_reflect.rb:top_helper""#,
    ]);
    assert!(!json.contains(r#""id":"attrs_reflect.rb:Config.default""#), "keyword option became a method: {json}");
    assert!(!json.contains(r#""id":"attrs_reflect.rb:Service.instance_writer""#), "keyword option became a method: {json}");
    assert!(!json.contains(r#"".top_helper""#), "top-level module_function got a leading dot: {json}");
}

/// The symbols, imports, edges and flows one reader writes for a multi-file tree.
fn build_tree(name: &str, files: &[(&str, &str)], reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-ruby-tree-{}-{name}{reader}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, body) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a temporary directory");
        }
        std::fs::write(&path, body).expect("the sample is written");
    }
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

#[track_caller]
fn record_tree(name: &str, files: &[(&str, &str)]) -> String {
    let mut records: Vec<String> = readers().iter().map(|reader| build_tree(name, files, reader)).collect();
    assert!(records.windows(2).all(|pair| pair[0] == pair[1]), "the readers differ:\n{}", records.join("\n\n"));
    records.swap_remove(0)
}

/// Cross-file inheritance, mixins (`include`/`prepend`/`extend`), `override` edges,
/// and `super` / `super(args)` calls resolve through `require_relative` and `autoload`.
#[test]
fn cross_file_inheritance_mixins_and_super() {
    let json = record_tree(
        "inherit_super",
        &[
            (
                "base.rb",
                r#"module Core
  class Base
    def initialize(name)
      @name = name
    end
    def greet
      @name
    end
    def inherited_only
      42
    end
  end
end
"#,
            ),
            (
                "helper.rb",
                r#"module Helper
  def assist
    1
  end
end
"#,
            ),
            (
                "child.rb",
                r#"require_relative "base"
autoload :Helper, "helper"

class Child < Core::Base
  include Helper

  def initialize(name)
    super(name)
  end

  def greet
    super
    inherited_only
    self.assist
  end
end
"#,
            ),
        ],
    );
    holds(&json, &[
        r#""caller":"child.rb:Child.initialize","callee":"base.rb:Base.initialize","line":8,"kind":"call","tag":"EXTRACTED","strategy":"super""#,
        r#""caller":"child.rb:Child.greet","callee":"base.rb:Base.greet","line":12,"kind":"call","tag":"EXTRACTED","strategy":"super""#,
        r#""caller":"child.rb:Child.greet","callee":"base.rb:Base.inherited_only","line":13,"kind":"call","tag":"INFERRED","strategy":"same-class""#,
        r#""caller":"child.rb:Child.greet","callee":"helper.rb:Helper.assist","line":14,"kind":"call","tag":"INFERRED","strategy":"same-class""#,
        r#""caller":"child.rb:Child.greet","callee":"base.rb:Base.greet","line":11,"kind":"inherit","tag":"EXTRACTED","strategy":"override""#,
    ]);
    assert!(!json.contains("swift-type"), "Ruby cross-file call was tagged swift-type:\n{json}");
}

/// Cross-file `Class.new`, qualified `Mod::Cls.new` / `Mod::Cls.method`, no-paren
/// chained `Cls.new.run`, and cross-file typed variables (`x = Cls.new; x.run`).
#[test]
fn cross_file_constructors_qualified_constants_and_typed_vars() {
    let json = record_tree(
        "ctors_qualified",
        &[
            (
                "worker.rb",
                r#"module Jobs
  class Worker
    def initialize(id)
      @id = id
    end
    def self.build
      new(0)
    end
    def run
      @id
    end
  end

  class Custom
    def self.new
      allocate
    end
    def work
      1
    end
  end
end
"#,
            ),
            (
                "main.rb",
                r#"require_relative "worker"

def driver
  w = Jobs::Worker.new(1)
  w.run
  Jobs::Worker.build
  Jobs::Worker.new.run
  Jobs::Worker.new(2).run
  Jobs::Custom.new
end
"#,
            ),
        ],
    );
    holds(&json, &[
        r#""caller":"main.rb:driver","callee":"worker.rb:Worker.initialize","line":4,"kind":"call","tag":"EXTRACTED","strategy":"star-import""#,
        r#""caller":"main.rb:driver","callee":"worker.rb:Worker.run","line":5,"kind":"call","tag":"INFERRED","strategy":"typed-variable""#,
        r#""caller":"main.rb:driver","callee":"worker.rb:Worker.build","line":6,"kind":"call","tag":"EXTRACTED","strategy":"star-import""#,
        r#""caller":"main.rb:driver","callee":"worker.rb:Worker.run","line":7,"kind":"call","tag":"INFERRED","strategy":"receiver-call""#,
        r#""caller":"main.rb:driver","callee":"worker.rb:Worker.run","line":8,"kind":"call","tag":"INFERRED","strategy":"receiver-call""#,
        r#""caller":"main.rb:driver","callee":"worker.rb:Custom.new","line":9,"kind":"call","tag":"EXTRACTED","strategy":"star-import""#,
    ]);
}

#[test]
fn backslash_continuation_and_heredoc_lead_preserve_line_numbers() {
    let body = r##"class Runner
  def current_version
    "1.0"
  end

  def report
    warn \
      "running #{current_version}"
    finish
  end

  def heredoc_call
    msg = <<~TXT
      v=#{current_version}
    TXT
    finish
  end

  def finish
    1
  end
end
"##;
    holds(&record("continuations.rb", body), &[
        r#""caller":"continuations.rb:Runner.report","callee":"continuations.rb:Runner.current_version","line":8,"#,
        r#""caller":"continuations.rb:Runner.report","callee":"continuations.rb:Runner.finish","line":9,"#,
        r#""caller":"continuations.rb:Runner.heredoc_call","callee":"continuations.rb:Runner.current_version","line":14,"#,
        r#""caller":"continuations.rb:Runner.heredoc_call","callee":"continuations.rb:Runner.finish","line":16,"#,
        r#""name":"finish","owner":"Runner","file":"continuations.rb","line":19,"end_line":21,"kind":"function""#,
    ]);
}
