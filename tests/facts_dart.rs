//! Dart facts: what the token reader and the CST write for the same source, and
//! that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_dart`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the tokens if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-dart-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder of the sample");
        std::fs::write(path, body).expect("the sample is written");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .args(reader)
        .env("RG_AUDIT", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("UTF-8 output")
}

/// The CST reader is chosen for `files`, both readers write `facts`, and
/// neither writes one of `absent`.
#[track_caller]
fn all(name: &str, files: &[(&str, &str)], facts: &[&str], absent: &[&str]) {
    let audited = build(name, files, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, files, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    all(name, &[("a.dart", body)], facts, absent);
}

#[test]
fn a_library_declares_types_and_what_they_hold() {
    let body = r##"@immutable
abstract class Point<T extends num> extends Base with Named implements Comparable<Point> {
  Point(this.x, {super.key, required int by}) : assert(by > 0), _y = by, super.at(by) { check(by); }
  const Point.zero() : this(0, by: 1);
  factory Point.of(String text) => Point.parse(text);
  final T x;
  int get y => _y;
  set y(int value) { _y = value; }
  @override
  Point operator +(Point other) => merge(other);
  external void draw();
  void _check(int by);
}
enum Flag implements Named { on(1), off(first()); const Flag(this.code); final int code; bool isOn() => this == on; }
extension Twice on int { int twice() => this * 2; }
extension type Id(int value) { Id next() => Id(value + 1); }
typedef Done = void Function(int code);
class _Hidden { void shown() {} }
void get(int set) { get(set); }
"##;
    let facts = [
        r#""name":"Point","owner":"","file":"a.dart","line":2,"end_line":13,"kind":"class","lang":"DART","params":[],"bases":["Base","Named","Comparable"],"visibility":"public""#,
        r#""name":"Point","owner":"Point","file":"a.dart","line":3,"end_line":3,"kind":"function","lang":"DART","params":["x","key","by"]"#,
        r#""name":"zero","owner":"Point","file":"a.dart","line":4"#,
        r#""name":"of","owner":"Point","file":"a.dart","line":5"#,
        r#""name":"y","owner":"Point","file":"a.dart","line":7"#,
        r#""name":"y","owner":"Point","file":"a.dart","line":8,"end_line":8,"kind":"function","lang":"DART","params":["value"]"#,
        r#""name":"operator+","owner":"Point","file":"a.dart","line":10,"end_line":10,"kind":"function","lang":"DART","params":["other"],"visibility":"public""#,
        r#""name":"draw","owner":"Point","file":"a.dart","line":11"#,
        r#""name":"_check","owner":"Point","file":"a.dart","line":12,"end_line":12,"kind":"function","lang":"DART","params":["by"]}"#,
        r#""name":"Flag","owner":"","file":"a.dart","line":14,"end_line":14,"kind":"class""#,
        r#""name":"off","owner":"Flag","file":"a.dart","line":14"#,
        r#""name":"isOn","owner":"Flag","file":"a.dart","line":14"#,
        r#""name":"twice","owner":"Twice","file":"a.dart","line":15"#,
        r#""name":"Id","owner":"Id","file":"a.dart","line":16,"end_line":16,"kind":"function","lang":"DART","params":["value"]"#,
        r#""name":"shown","owner":"_Hidden","file":"a.dart","line":18,"end_line":18,"kind":"function","lang":"DART","params":[]}"#,
        r#""name":"get","owner":"","file":"a.dart","line":19,"end_line":19,"kind":"function","lang":"DART","params":["set"]"#,
    ];
    both("declares", body, &facts, &[r#""name":"Done""#, r#""name":"assert""#, r#"["override""#]);
}

#[test]
fn a_call_is_followed_through_imports_and_parts() {
    let body = r##"import "lib.dart" show Base, helper;
import "package:own/tools.dart" as tools;
export "rest.dart";
part "piece.dart";
class Point extends Base { Point(int x); static Point make() => Point(1); void check(int by) {} }
void main(List<String> args) {
  Point point = Point(1);
  point.check(3);
  helper();
  tools.run(point);
  pieceOf(point);
  restOf(Point.make());
  hidden();
}
"##;
    let files = [
        ("a.dart", body),
        ("lib.dart", "class Base { void init() {} }\nvoid helper() {}\nvoid hidden() {}\n"),
        ("lib/tools.dart", "library own;\nvoid run(Object value) {}\n"),
        ("lib/own.dart", "export \"tools.dart\";\n"),
        ("rest.dart", "void restOf(Object value) {}\n"),
        ("piece.dart", "part of \"a.dart\";\nvoid pieceOf(Object value) {}\n"),
    ];
    let facts = [
        r#"["Point",7,"a.dart:Point",null,1]"#,
        r#"["point.check",8,"a.dart:Point.check",null,0]"#,
        r#"["helper",9,"lib.dart:helper",null,0]"#,
        r#"["tools.run",10,"lib/tools.dart:run",null,0]"#,
        r#"["pieceOf",11,"piece.dart:pieceOf",null,0]"#,
        r#"["restOf",12,"rest.dart:restOf",null,0]"#,
        r#"["Point.make",12,"a.dart:Point.make",null,0]"#,
        r#"["hidden",13,null,null,0]"#,
    ];
    all("imports", &files, &facts, &[]);
}

#[test]
fn a_pattern_binds_its_names_and_not_its_labels() {
    let body = r##"void f(int n, Object shape) {
  var (a, b) = split(n), c = 1;
  final kind = switch (shape) {
    Circle(radius: var r) when r > n => area(r),
    [int first, ..._] || {"k": int first} => first,
    State.idle => n,
    _ => throw StateError("no"),
  };
  if (shape case Box(:final width) when width > 0) use(width);
  var (size: q, :w) = shape;
}
"##;
    let facts = [
        r#"["a",2,["a","b"],["c",0,0,[["n","n"]]],0]"#,
        r#"["a",2,["c"],0,0]"#,
        r#"["a",4,["r"],["n","shape"],0]"#,
        r#"["a",5,["first"],["n","shape"],0]"#,
        r#"["State.idle",6,null,null,0]"#,
        r#"["a",9,["width"],["n","shape"],0]"#,
        r#"["a",10,["q","w"],["n","shape"],0]"#,
    ];
    both("patterns", body, &facts, &[r#""radius""#, r#""size""#]);
}

#[test]
fn a_statement_runs_what_is_written_in_it() {
    let body = r##"f(int n, List<int> xs, Job job) async {
  final names = <String>[for (final x in xs) "${label(x)} $n", if (n > 1) ...rest(job) else "none"];
  job
    ..start(n)
    ..size = n
    ..done?.call(names);
  xs.map((x) => x + n).where((y) { return keep(y); }).toList();
  try { await job.run(n); } on IOError catch (error) { log(error); } finally { job.stop(); }
  for (var i = 0, j = n; i < j; i++) step(i);
  label: while (n > 0) { if (done()) break label; continue; }
  int local(int k) => k < n ? k : f<int>(k);
  const bar.Wide(1);
  new Set<int>.from(xs);
  return job.items![0].name;
}
final raw = r"$no {call()}" "tail", many = """a ${"in ${deep(1)}"} b""";
/* outer /* inner() */ still() */
"##;
    let facts = [
        r#"["label",2,null,null,0]"#,
        r#"["rest",2,null,null,0]"#,
        r#"["a",5,["job.size"],["n","n"],0]"#,
        r#"["job.done.call",6,null,null,0]"#,
        r#"["a",7,["x"],["n","xs"],0]"#,
        r#"["keep",7,null,null,0]"#,
        r#"["log",8,null,null,0]"#,
        r#"["job.stop",8,null,null,0]"#,
        r#"["step",9,null,null,0]"#,
        r#"["done",10,null,null,0]"#,
        r#"["f",11,"a.dart:f",null,0]"#,
        r#"["bar.Wide",12,null,null,0]"#,
        r#"["Set.from",13,null,null,0]"#,
        r#"["r",14,["n","job.items"]]"#,
        r#"["deep",16,null,null,0]"#,
    ];
    both("statements", body, &facts, &[r#"["call""#, r#"["inner""#, r#"["still""#, r#"["n","bar.Wide"]"#]);
}

/// A chain is read in a loop, so its length does not matter.
#[test]
fn a_long_chain_keeps_the_tree() {
    let arms: String = (0..600).map(|at| format!("if (n == {at}) {{ step{at}(); }} else ")).collect();
    let body = format!("void f(int n) {{\n  {arms}{{ last(); }}\n}}\n");
    both("chain", &body, &[r#"["step0",2,null,null,0]"#, r#"["step599",2,null,null,0]"#, r#"["last",2,null,null,0]"#], &[]);
}

#[test]
fn a_typedef_alias_declares_its_type_and_base() {
    let body = r#"typedef Alias = b.Target;
typedef MemoryAllocations = FlutterMemoryAllocations;
typedef WidgetStateMap<T> = Map<String, T>;
typedef Callback = void Function(int x);
typedef Builder = Widget Function(BuildContext ctx);
typedef Pair = (int, String);
typedef Legacy(int x);
"#;
    let facts = [
        r#""name":"Alias""#,
        r#""bases":["b.Target"]"#,
        r#""name":"MemoryAllocations""#,
        r#""bases":["FlutterMemoryAllocations"]"#,
        r#""name":"WidgetStateMap""#,
        r#""bases":["Map"]"#,
    ];
    both("typedefs", body, &facts, &[r#""name":"Callback""#, r#""name":"Builder""#, r#""name":"Pair""#, r#""name":"Legacy""#]);
}

#[test]
fn a_hide_clause_blocks_hidden_names_from_imports() {
    let files = [
        (
            "a.dart",
            r#"import "lib.dart" hide secret, SecretBox;
import "lib.dart" as pref hide secret;
void main(SecretBox box) {
  openFn();
  secret();
  pref.openFn();
  pref.secret();
  box.ping();
}
"#,
        ),
        (
            "lib.dart",
            "void openFn() {}\nvoid secret() {}\nclass SecretBox { void ping() {} }\n",
        ),
    ];
    let facts = [
        r#"["openFn",4,"lib.dart:openFn",null,0]"#,
        r#"["secret",5,null,null,0]"#,
        r#"["pref.openFn",6,"lib.dart:openFn",null,0]"#,
        r#"["pref.secret",7,null,"lib.dart.secret",0]"#,
        r#"["box.ping",8,null,null,0]"#,
    ];
    all("hide", &files, &facts, &[r#""callee":"lib.dart:secret""#, r#""callee":"lib.dart:SecretBox.ping""#]);
}

#[test]
fn typed_vars_super_and_typedefs_follow_open_and_prefixed_imports() {
    let files = [
        (
            "base.dart",
            r#"class Controller {
  Controller(int n);
  void tap() {}
  void dispose() {}
}
"#,
        ),
        (
            "tester.dart",
            r#"import "base.dart";
class WidgetTester extends Controller {
  WidgetTester() : super(1);
  void pumpWidget() {}
  @override
  void dispose() { super.dispose(); }
}
"#,
        ),
        (
            "barrel.dart",
            "export \"tester.dart\";\n",
        ),
        (
            "app.dart",
            r#"import "barrel.dart";
import "base.dart" as b;
typedef AliasCtrl = b.Controller;
void run(WidgetTester tester, b.Controller ctrl, AliasCtrl alias) {
  tester.pumpWidget();
  tester.tap();
  ctrl.tap();
  alias.tap();
}
"#,
        ),
    ];
    let facts = [
        r#"["super",3,"base.dart:Controller",null,0]"#,
        r#"["super.dispose",6,"base.dart:Controller.dispose",null,0]"#,
        r#""caller":"tester.dart:WidgetTester.dispose","callee":"base.dart:Controller.dispose""#,
        r#"["tester.pumpWidget",5,"tester.dart:WidgetTester.pumpWidget",null,0]"#,
        r#"["tester.tap",6,"base.dart:Controller.tap",null,0]"#,
        r#"["ctrl.tap",7,"base.dart:Controller.tap",null,0]"#,
        r#"["alias.tap",8,"base.dart:Controller.tap",null,0]"#,
    ];
    all("open_imports_and_super", &files, &facts, &[]);
}

#[test]
fn imported_top_level_vars_getters_chains_and_returns_resolve() {
    let files = [
        (
            "finders.dart",
            r#"class CommonFinders {
  void byType() {}
  void text() {}
}
const CommonFinders find = CommonFinders._();
const CommonFinders _privateFind = CommonFinders._();
void helper() {
  final CommonFinders localOnly = CommonFinders._();
  localOnly.text();
}
"#,
        ),
        (
            "canvas.dart",
            r#"class PaintPattern {
  void rrect() {}
}
PaintPattern get paints => PaintPattern();
PaintPattern makePattern() => PaintPattern();
"#,
        ),
        (
            "binding.dart",
            r#"class Resolver {
  void register() {}
}
class Binding {
  static Binding get instance => Binding();
  final Resolver resolver = Resolver();
}
class TestTextInput {
  void receiveAction() {}
}
class WidgetTester {
  TestTextInput get testTextInput => TestTextInput();
}
"#,
        ),
        (
            "barrel.dart",
            r#"export "finders.dart";
export "canvas.dart";
export "binding.dart";
"#,
        ),
        (
            "test.dart",
            r#"import "barrel.dart";
import "barrel.dart" as pref;
import "finders.dart" hide find;
void main(WidgetTester tester) {
  find.byType();
  paints.rrect();
  pref.find.text();
  tester.testTextInput.receiveAction();
  Binding.instance.resolver.register();
  makePattern().rrect();
  _privateFind.byType();
  localOnly.text();
}
"#,
        ),
        (
            "hidden_test.dart",
            r#"import "barrel.dart" hide find;
void check() {
  find.byType();
}
"#,
        ),
    ];
    let facts = [
        r#"["find.byType",5,"finders.dart:CommonFinders.byType",null,0]"#,
        r#"["paints.rrect",6,"canvas.dart:PaintPattern.rrect",null,0]"#,
        r#"["pref.find.text",7,"finders.dart:CommonFinders.text",null,0]"#,
        r#"["tester.testTextInput.receiveAction",8,"binding.dart:TestTextInput.receiveAction",null,0]"#,
        r#"["Binding.instance.resolver.register",9,"binding.dart:Resolver.register",null,0]"#,
        r#"[".rrect",10,"canvas.dart:PaintPattern.rrect",null,0]"#,
        r#"["_privateFind.byType",11,null,null,0]"#,
        r#"["localOnly.text",12,null,null,0]"#,
        r#"["find.byType",3,null,null,0]"#,
    ];
    all("dart_globals_and_chains", &files, &facts, &[]);
}
