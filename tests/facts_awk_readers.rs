//! What both Awk readers write: the token reader and the CST walk build
//! one tree, and one writer records it.
//!
//! Run with `cargo test --features "deep parser" --test facts_awk_readers`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the tokens if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-awk-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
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
    all(name, &[("a.awk", body)], facts, absent);
}


#[test]
fn a_call_is_followed_through_files_and_namespaces() {
    let body = r##"@include "lib/tools"
@include "more.awk"
@load "filefuncs"
@namespace "shop"
BEGIN { tools::open(1); total = price(2); awk::show(total); split("a b", parts) }
function price(n) { return n * rate() }
function awk::show(x) { print x }
function rate() { return 2 }
"##;
    let files = [
        ("a.awk", body),
        ("lib/tools.awk", "@namespace \"tools\"\nfunction open(n) { return n }\n"),
        ("more.awk", "function rate() { return 1 }\nfunction split(a) { return a }\n"),
    ];
    let facts = [
        r#""name":"shop","owner":"","file":"a.awk","line":4,"end_line":8,"kind":"class","lang":"AWK""#,
        r#""name":"price","owner":"shop","file":"a.awk","line":6,"end_line":6,"kind":"function","lang":"AWK","params":["n"]"#,
        r#""name":"show","owner":"","file":"a.awk","line":7"#,
        r#"["tools.open",5,"lib/tools.awk:tools.open",null,0]"#,
        r#"["price",5,"a.awk:shop.price",null,0]"#,
        r#"["show",5,"a.awk:show",null,0]"#,
        r#"["split",5,null,null,0]"#,
        r#"["rate",6,"a.awk:shop.rate",null,0]"#,
        r#""module":"filefuncs.so""#,
    ];
    all("files", &files, &facts, &[]);
}

#[test]
fn a_namespaced_awk_function_shadows_a_gawk_builtin_only_in_its_namespace() {
    let body = r##"BEGIN { t = systime() }
@namespace "testing"
function strftime(mesg) { return mesg }
function systime() { return 1 }
BEGIN { s = strftime("x"); q = testing::systime() }
@namespace "awk"
BEGIN { v = strftime("%H"); w = systime(); st = "systime"; u = @st() }
function foofoo::xxx() { return 1 }
BEGIN { z = foofoo::xxx() }
"##;
    let facts = [
        r#"["systime",1,null,null,0]"#,
        r#"["strftime",5,"a.awk:testing.strftime",null,0]"#,
        r#"["testing.systime",5,"a.awk:testing.systime",null,0]"#,
        r#"["strftime",7,null,null,0]"#,
        r#"["systime",7,null,null,0]"#,
        r#"["foofoo.xxx",9,"a.awk:foofoo.xxx",null,0]"#,
    ];
    let absent = [
        r#"["systime",1,"a.awk:testing.systime""#,
        r#"["systime",7,"a.awk:testing.systime""#,
        r#"["strftime",7,"a.awk:testing.strftime""#,
    ];
    both("namespaces_builtins", body, &facts, &absent);
}

#[test]
fn what_a_call_stores_into_is_bound() {
    let body = r##"function parse(line, i,   n, parts) {
  n = split(line, parts, /[(){}"\/]/)
  match(line, /a+/, found)
  sub(/x/, "y")
  gsub(/x/, "y", parts[i])
  asort(parts, sorted)
  getline
  getline word < (dir "/" file)
  "date" | getline now
  while ((cmd | getline row) > 0) use(row)
  $2 = up($3)
  $0 = tolower($0)
  a[n, i]++
  half = n / 2 / i
  delete a[key(i)]
  if (x = first(n)) return parts[pick(i)]
  else if (n in parts) exit code
  else return
}
"##;
    let facts = [
        r#""params":["line","i","n","parts"]"#,
        r#"["a",2,["parts"],["c",0,0,[["n","line"],["n","parts"],0]],0],["a",2,["n"],["n","parts"],0]"#,
        r#"["a",3,["found"],["c",1,0,"#,
        r#"["a",4,["$0"],["c",2,0,[0,0]],1]"#,
        r#"["a",5,["parts"],["c",3,0,[0,0,["n","parts"]]],1]"#,
        r#"["a",6,["sorted"],["c",4,0,[["n","parts"],["n","sorted"]]],0]"#,
        r#"["a",7,["$0"],["c",5,0,[]],0]"#,
        r#"["a",8,["word"],["c",6,0,[["m",[["n","dir"],["n","file"]]]]],0]"#,
        r#"["a",9,["now"],["c",7,0,[0]],0]"#,
        r#"["a",10,["row"],["c",8,0,[["n","cmd"]]],0]"#,
        r#"["a",11,["$0"],["c",10,0,[["n","$0"]]],1]"#,
        r#"["a",12,["$0"],["c",11,0,[["n","$0"]]],0]"#,
        r#"["a",14,["half"],["m",[["n","n"],["n","i"]]],0]"#,
        r#"["key",15,null,null,0]"#,
        r#"["a",16,["x"],["c",13,0,[["n","n"]]],0]"#,
        r#"["r",16,["m",[["n","parts"],["c",14,0,[["n","i"]]]]]]"#,
        r#"["exit",17,null,null,0]"#,
        r#"["r",18,0]"#,
    ];
    both("stores", body, &facts, &[r#"["delete""#, r#"["a",11,["$0"],["c",10,0,[["n","$0"]]],0]"#]);
}

#[test]
fn a_rule_runs_for_the_lines_it_matches() {
    let body = r##"BEGIN { FS = ":" ; count = 0 }
/^#/ { next }
$1 ~ /a/ && NF > 3
/start/, stop($2) { show($0) }
function show(s) { print s > out(s); print; printf("%s\n", s) | "sort"; print(s, 1) >> "x" }
END { print count " of", NR
  close("sort") }
"##;
    let facts = [
        r#""kind":"module""#,
        r#"["a",1,["FS"],0,0],["a",1,["count"],0,0],["b"],["j"]"#,
        r#"["x",3,["m",[["n","$0"],["n","NF"]]]],["b"],["x",3,["c",0,0,[["n","$0"]]]],["j"]"#,
        r#"["x",4,["c",1,0,[["n","$0"]]]],["b"],["x",4,["c",2,0,[["n","$0"]]]],["j"]"#,
        r#"["show",4,"a.awk:show",null,0]"#,
        r#"["x",5,["c",0,0,[["n","s"],["c",1,0,[["n","s"]]]]]]"#,
        r#"["x",5,["c",2,0,[["n","$0"]]]]"#,
        r#"["x",5,["c",3,0,[0,["n","s"],0]]]"#,
        r#"["x",6,["c",3,0,[["n","count"],["n","NR"]]]]"#,
    ];
    both("rules", body, &facts, &[r#"["next""#, r#"["BEGIN""#, r#"["END""#]);
}

#[test]
fn a_statement_branches_and_repeats() {
    let body = r##"function run(kind, n) {
  switch (kind) {
  case "a":
    n = one()
    break
  case /b+/:
  case 3:
    n = two()
  default:
    n = three()
  }
  for (i = 0; i < size(n); i++) step(i)
  for (k in table) visit(k, table[k])
  do { n-- } while (more(n))
  for (;;) break
  fn = "one"
  @fn(n, last())
  return n ? yes(n) : no(n)
}
"##;
    let facts = [
        r#"["x",2,["n","kind"]],["b"],["a",4,["n"],["c",0,0,[]],0],["e"],["a",8,["n"],["c",1,0,[]],0],["e"],["f"],["a",10,["n"],["c",2,0,[]],0],["j"]"#,
        r#"["a",12,["i"],0,0],["x",12,["m",[["n","i"],["c",3,0,[["n","n"]]]]]],["b"],["x",12,["c",4,0,[["n","i"]]]]"#,
        r#"["a",13,["k"],["n","table"],0],["b"],["x",13,["c",5,0,[["n","k"],["n","table"]]]],["j"]"#,
        r#"["one",17,null,null,0]"#,
        r#"["x",17,["c",7,0,[["n","n"],["c",8,0,[]]]]]"#,
        r#"["r",18,["m",[["n","n"],["c",9,0,[["n","n"]]],["c",10,0,[["n","n"]]]]]]"#,
    ];
    both("statements", body, &facts, &[r#"["fn",17"#, r#"["switch""#, r#"["while""#]);
}

#[test]
fn indirect_calls_follow_known_string_bindings() {
    let body = r##"function one(x) { return x }
BEGIN {
  f = "one"
  @f(1)
  f = "awk::length"
  n = @f("abc")
  g = "one"
  if (c) g = "two"
  @g(n)
  f = "one"
  f = unknown
  @f(n)
}
"##;
    let facts = [
        r#"["one",4,"a.awk:one",null,0]"#,
        r#"["x",4,["c",0,0,[0]]]"#,
        r#"["length",6,null,null,0]"#,
        r#"["a",6,["n"],["c",1,0,[0]],0]"#,
        r#"["x",9,["m",[["n","g"],["n","n"]]]]"#,
        r#"["x",12,["m",[["n","f"],["n","n"]]]]"#,
    ];
    let absent = [
        r#"["x",4,["m""#,
        r#"["x",6,["m""#,
        r#"["one",9"#,
        r#"["two",9"#,
        r#"["one",12"#,
    ];
    both("indirect", body, &facts, &absent);
}

#[test]
fn text_regexes_and_joined_values_are_not_calls() {
    let body = r##"# not_called(1) {
BEGIN {
  a = "not_called(2) { \" }" # }
  b = /not_called(3)[/"{]/
  c = n / not_a_regex / 2
  d = one (two) three
  e = one(two) three
  f = (a) (b)
  if (a) /x/ ; else c = d
  g = a \
    b
  print a, b > "f" ".x"
  i = j = k += 2
  x["a"]["b"] = m[1](n)
  if (!(a in b) && (1, 2) in c && c ~ d) last()
}
func old(a) { return a };
function f(a,
           b)
{ return a b }
"##;
    let facts = [
        r#"["a",4,["b"],0,0]"#,
        r#"["a",5,["c"],["m",[["n","n"],["n","not_a_regex"]]],0]"#,
        r#"["a",6,["d"],["m",[["n","one"],["n","two"],["n","three"]]],0]"#,
        r#"["a",7,["e"],["m",[["c",0,0,[["n","two"]]],["n","three"]]],0]"#,
        r#"["a",8,["f"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["a",9,["c"],["n","d"],0]"#,
        r#"["a",10,["g"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["a",13,["k"],0,1],["a",13,["j"],["n","k"],0],["a",13,["i"],["n","j"],0]"#,
        r#"["a",14,["x"],["m",[["n","m"],["n","n"]]],1]"#,
        r#"["last",15,null,null,0]"#,
        r#""name":"old","owner":"","file":"a.awk","line":17"#,
        r#""name":"f","owner":"","file":"a.awk","line":18,"end_line":20,"kind":"function","lang":"AWK","params":["a","b"]"#,
    ];
    both("text", body, &facts, &[r#"["not_called""#, r#"["one",6"#, r#"["m",14"#]);
}

#[test]
fn split_and_patsplit_bind_fourth_seps_array_and_awk_builtins() {
    let body = r#"BEGIN {
  n = split(line, parts, /:/, seps)
  patsplit(line, fields, /[a-z]+/, gaps)
  split(line, table[1], ",", raw_seps)
  split(line, same, ",", same)
  m = awk::length
  awk::split (line, qparts, ":", qseps)
}
"#;
    let facts = [
        // 4-arg split binds both parts and seps in one assignment and exposes both to `n`.
        r#"["a",2,["parts","seps"],["c",0,0,[["n","line"],["n","parts"],0,["n","seps"]]],0],["a",2,["n"],["m",[["n","parts"],["n","seps"]]],0]"#,
        // 4-arg patsplit as statement binds both fields and gaps.
        r#"["a",3,["fields","gaps"],["c",1,0,[["n","line"],["n","fields"],0,["n","gaps"]]],0]"#,
        // Mixed weakness (indexed target + whole target) emits separate weak/strong bindings.
        r#"["a",4,["table"],["c",2,0,[["n","line"],["n","table"],0,["n","raw_seps"]]],1],["a",4,["raw_seps"],["c",2,0,[["n","line"],["n","table"],0,["n","raw_seps"]]],0]"#,
        // Duplicate target in args 1 and 3 deduplicates to a single binding.
        r#"["a",5,["same"],["c",3,0,[["n","line"],["n","same"],0,["n","same"]]],0]"#,
        // Bare `awk::length` resolves to `length($0)` without `awk::` prefix.
        r#"["length",6,null,null,0]"#,
        r#"["a",6,["m"],["c",4,0,[["n","$0"]]],0]"#,
        // `awk::split (line, qparts, ":", qseps)` with whitespace before `(` is a call binding both arrays.
        r#"["a",7,["qparts","qseps"],["c",5,0,[["n","line"],["n","qparts"],0,["n","qseps"]]],0]"#,
    ];
    both("split_seps_and_awk_builtins", body, &facts, &[r#"["awk::length""#, r#"["awk::split""#]);
}
