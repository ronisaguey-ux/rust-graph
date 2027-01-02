//! Nim facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows one reader writes for `body`.
fn build(file: &str, body: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-nim-{}-{file}{reader}", std::process::id()));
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
fn a_module_offers_what_it_marks_and_what_it_hands_on() {
    let body = r##"import std/[os, tables as t], pkg/chronos
import strutils except split
from "shapes/base" import Round, area
include inner
export strutils, base.Round
type
  Shape* {.pure.} = ref object of Round
    name*: string
    case kind*: Kind
    of circle:
      radius: float = pi(3)
    else: discard
  Kind = enum circle, square = (1, "sq")
  Handler = proc (s: Shape): int {.closure.}
const Limit* {.intdefine.} = 10
var
  seen, kept: Table[string, int]
  (low, high) = bounds(1)
proc area*[T: SomeNumber](self: Shape, scale = unit(2), rest: varargs[T]): float {.inline.} =
  self.radius * scale
func `$`*(s: Shape): string = s.name
proc `name=`*(s: Shape, value: string) =
  s.name = value
iterator each*(s: Shape): int =
  yield s.kind.ord
proc later(s: Shape): int
proc later(s: Shape): int = 3
"##;
    let shapes = record("shapes.nim", body);
    holds(&shapes, &[
        r#""name":"Shape","owner":"","file":"shapes.nim","line":7,"end_line":12,"kind":"class""#,
        r#""name":"$""#,
        r#""name":"name=""#,
        r#""params":["self","scale","rest"]"#,
        r#"["a",15,["Limit"],0,0]"#,
        r#"["a",18,["low","high"],["c",0,0,[0]],0]"#,
        r#"["a",19,["scale"],["c",0,0,[0]],1]"#,
        r#"["a",23,["s.name"],["n","value"],0]"#,
        r#"["r",25,["n","s.kind.ord"]]"#,
        r#""module":"std/tables","name":"","alias":"t","star":true"#,
        r#""module":"chronos","name":"","alias":"chronos","star":false"#,
        r#""module":"shapes/base","name":"Round","alias":"Round""#,
        r#""module":"inner","name":"","alias":"","star":true"#,
        r#""module":"strutils","name":"","alias":"","star":true"#,
    ]);
    assert_eq!(shapes.matches(r#""name":"later""#).count(), 1, "a declaration ahead of the body is no second symbol");
}

#[test]
fn a_body_branches_loops_and_ends_with_its_value() {
    let body = r##"proc run(xs: seq[int], out1: File): int =
  let head = if xs.len > 0: first(xs) elif quiet: 1 else: second xs
  let kind = case head
    of 1, 2: "low"
    of 3 .. 5: middle(head)
    else: "high"
  for i, x in pairs(xs):
    if x == 2 and not skip(x): continue
    elif x in {1, 3}:
      result += x
    else: discard
  while true:
    if done(): break
  try:
    risky(head)
  except IOError, OSError as e:
    log e.msg
  except CatchableError:
    raise newException(ValueError, "no " & kind)
  finally:
    close out1
  block search:
    break search
  when defined(windows):
    cast[int](head)
  else:
    addr(head)
  defer: release()
  return head
"##;
    holds(&record("flow.nim", body), &[
        r#"["a",2,["head"],["m",[["c",0,0,[["n","xs"]]],["c",1,0,[["n","xs"]]]]],0]"#,
        r#"["a",3,["kind"],["c",2,0,[["n","head"]]],0]"#,
        r#"["a",7,["i","x"],["c",3,0,[["n","xs"]]],0]"#,
        r#"["a",10,["result"],["n","x"],1]"#,
        r#"["a",16,["e"],0,0]"#,
        r#"["x",17,["c",7,0,[["n","e.msg"]]]]"#,
        r#"["x",19,["c",8,0,[["n","ValueError"],["n","kind"]]]]"#,
        r#"["x",21,["c",9,0,[["n","out1"]]]]"#,
        r#"["r",29,["n","head"]]"#,
    ]);
}

#[test]
fn a_call_is_written_with_and_without_parentheses() {
    let body = r##"echo "a", b(1), c
foo.bar x, y
foo.bar(x).baz[1].qux
let r = xs.mapIt(it + 1).filterIt(it > 2)
spawn work(1)
withLock lock:
  go()
run "one", proc (x: int): int =
  x * 2
do_it(x) do (a: int) -> int:
  a + 1
let f = (x: int) => x + 1
let s = @[1, two(2)]
let o = Point(x: 1, y: get(2))
let c = newSeq[int](3)
let v = -a + b.c * d[1]
x[i].y = 4
x += 1
a.b = c
assert x is int
r"raw\"
doc"""text"""
fmt"{a}"
if a: b() else: c()
"##;
    holds(&record("calls.nim", body), &[
        r#"["x",1,["c",0,0,[0,["c",1,0,[0]],["n","c"]]]]"#,
        r#"["x",2,["c",2,["n","foo"],[["n","x"],["n","y"]]]]"#,
        r#"["a",4,["r"],["c",6,["c",5,["n","xs"],[["n","it"]]],[["n","it"]]],0]"#,
        r#"["x",6,["c",9,0,[["n","lock"],["c",10,0,[]]]]]"#,
        r#"["x",10,["c",12,0,[["n","x"],["n","a"]]]]"#,
        r#"["a",14,["o"],["c",14,0,[["k","x",0],["k","y",["c",15,0,[0]]]]],0]"#,
        r#"["a",15,["c"],["c",16,0,[0]],0]"#,
        r#"["a",19,["a.b"],["n","c"],0]"#,
    ]);
}

#[test]
fn a_body_stands_in_a_bracket() {
    let body = r##"proc run() =
  each(xs, proc (x: int) =
    let y = step(x)
    save(y)
  , 2)
  let z = [if a: one() else: two(), 3]
"##;
    holds(&record("nested.nim", body), &[r#"["a",3,["y"],["c""#, r#"["a",6,["z"],["m",[["c""#]);
}

/// The edges between the files `a.nim` and `b.nim`.
fn edges(a: &str, b: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-nim-{}-edges{}{reader}", std::process::id(), a.len() + b.len()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.nim"), a).expect("the sample is written");
    std::fs::write(dir.join("b.nim"), b).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{reader} ends with {}", out.status);
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    graph.lines().filter(|line| line.contains("\"caller\":")).collect::<Vec<_>>().join("\n")
}

#[test]
fn an_import_binds_the_marked_names_of_a_module() {
    let base = "proc open*(a: int) = discard\nproc inner(a: int) = discard\n";
    for reader in readers() {
        let found = edges(base, "import a\nproc run(x: int) =\n  open(x)\n  x.open()\n  inner(x)\n", reader);
        assert_eq!(found.matches("a.nim:open").count(), 2, "{reader}: {found}");
        assert!(!found.contains("a.nim:inner"), "{reader}: a name without a star stays in its module: {found}");
        let found = edges(base, "import a except open\nproc run(x: int) =\n  a.open(x)\n", reader);
        assert!(found.contains("a.nim:open"), "{reader}: {found}");
    }
}

#[test]
fn an_export_exposes_local_and_named_imported_symbols() {
    let reexport = "from base import open, hidden as renamed\nexport open, renamed\n";
    holds(&record("reexport.nim", reexport), &[
        r#""line":2,"module":"base","name":"open","alias":"open""#,
        r#""line":2,"module":"base","name":"hidden","alias":"renamed""#,
    ]);
    let local_after = "proc exposed(x: int) = discard\nexport exposed\nproc stays_private(x: int) = discard\n";
    let local_before = "export exposed\nproc exposed(x: int) = discard\n";
    for reader in readers() {
        let found = edges(local_after, "import a\nproc run(x: int) =\n  exposed(x)\n  stays_private(x)\n", reader);
        assert!(found.contains("a.nim:exposed"), "{reader}: export after proc should expose it: {found}");
        assert!(!found.contains("a.nim:stays_private"), "{reader}: unexported proc stays private: {found}");
        let found = edges(local_before, "import a\nproc run(x: int) =\n  exposed(x)\n", reader);
        assert!(found.contains("a.nim:exposed"), "{reader}: export before proc should expose it: {found}");
    }
}

#[test]
fn std_namespace_imports_resolve_across_stdlib_subdirs() {
    for reader in readers() {
        let dir = std::env::temp_dir().join(format!("rg-nim-{}-std{reader}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("lib/pure/collections")).unwrap();
        std::fs::create_dir_all(dir.join("lib/core")).unwrap();
        std::fs::create_dir_all(dir.join("lib/std")).unwrap();
        std::fs::create_dir_all(dir.join("app/compat")).unwrap();

        std::fs::write(dir.join("lib/pure/strutils.nim"), "proc strip*(s: string): string = s\n").unwrap();
        std::fs::write(dir.join("lib/pure/collections/tables.nim"), "proc initTable*(): int = 0\n").unwrap();
        std::fs::write(dir.join("lib/core/macros.nim"), "proc error*(msg: string) = discard\n").unwrap();
        std::fs::write(dir.join("lib/std/compilesettings.nim"), "proc querySetting*(): string = \"\"\n").unwrap();
        std::fs::write(dir.join("lib/pure/os.nim"), "proc getEnv*(k: string): string = k\n").unwrap();
        std::fs::write(dir.join("app/compat/os.nim"), "proc compatEnv*(k: string): string = k\n").unwrap();
        std::fs::write(
            dir.join("app/compat/helper.nim"),
            "import os\nproc run*(k: string): string = compatEnv(k)\n",
        ).unwrap();
        std::fs::write(
            dir.join("app/main.nim"),
            concat!(
                "import std/[strutils, tables, macros, os, compileSettings]\n",
                "proc main*(s: string) =\n",
                "  let _ = strip(s)\n",
                "  let _ = initTable()\n",
                "  error(s)\n",
                "  let _ = getEnv(s)\n",
                "  let _ = querySetting()\n",
            ),
        ).unwrap();
        std::fs::write(
            dir.join("app/bare.nim"),
            "import os\nproc run*(k: string): string = getEnv(k)\n",
        ).unwrap();

        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().unwrap(), "--no-cache", reader, "--stdout"])
            .output()
            .expect("the binary runs");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(out.status.success(), "{reader} ends with {}", out.status);
        let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
        let calls: String = graph.lines().filter(|line| line.contains("\"caller\":")).collect::<Vec<_>>().join("\n");

        for expected in [
            "lib/pure/strutils.nim:strip",
            "lib/pure/collections/tables.nim:initTable",
            "lib/core/macros.nim:error",
            "lib/pure/os.nim:getEnv",
            "lib/std/compilesettings.nim:querySetting",
            "app/compat/os.nim:compatEnv",
        ] {
            assert!(calls.contains(expected), "{reader}: missing edge to {expected} in:\n{calls}");
        }
        assert_eq!(
            calls.matches("lib/pure/os.nim:getEnv").count(),
            2,
            "{reader}: both std/os and bare os should resolve to lib/pure/os.nim in:\n{calls}"
        );
    }
}
