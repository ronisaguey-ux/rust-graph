//! OCaml facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_ocaml`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `body`, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-ocaml-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.ml"), body).expect("the sample is written");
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

/// The CST reader is chosen for `body`, both readers write the same flows with
/// `facts` in them, and neither writes one of `absent`.
#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    let audited = build(name, body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, body, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[test]
fn a_name_is_applied_to_what_follows_it() {
    let body = r##"let area w h =
  let scale = ratio w in
  Printf.printf "%d (* no *)" (mul w h);
  if w > h then grow ~by:scale (shrink h) else Some (keep w)

let rec even = function 0 -> true | n -> odd (n - 1)
and odd n = n <> 0 && even (n - 1)
"##;
    let facts = [
        r#""name":"area","owner":"","file":"a.ml","line":1,"end_line":4,"kind":"function","lang":"ML","params":["w","h"]"#,
        r#"["a",2,["scale"],["c",0,0,[["n","w"]]],0]"#,
        r#"["Printf.printf",3,null,null,0],["mul",3,null,null,0]"#,
        r#"["c",3,0,[["k","by",["n","scale"]],["c",4,0,[["n","h"]]]]]"#,
        r#"["keep",4,null,null,0]"#,
        r#"["odd",6,"a.ml:odd",null,0]"#,
        r#"["even",7,"a.ml:even",null,0]"#,
    ];
    both("application", body, &facts, &[r#"["Some""#, r#"["no""#, r#""name":"scale""#]);
}

#[test]
fn a_module_owns_its_functions() {
    let body = r##"open Stdlib
module L = List
module type S = sig
  type t
  val make : int -> t
end
module Point = struct
  type t = { x : int; y : int }
  let make x = { x; y = zero x }
end
include Set.Make (struct
  type t = Point.t
  let compare a b = Point.order a b
end)
"##;
    let facts = [
        r#""id":"a.ml:S.make","name":"make","owner":"S""#,
        r#""id":"a.ml:Point","name":"Point","owner":"","file":"a.ml","line":7,"end_line":10,"kind":"class""#,
        r#""id":"a.ml:Point.make""#,
        r#"["zero",9,null,null,0]"#,
        r#""name":"compare","owner":"<anonymous>@11""#,
        r#"["Point.order",13,null,null,0]"#,
        r#""module":"Stdlib","name":"","alias":"Stdlib","star":true"#,
        r#""module":"List","name":"","alias":"L","star":false"#,
        r#""line":11,"module":"Set.Make","name":"","alias":"","star":true"#,
    ];
    both("modules", body, &facts, &[r#"["int""#, r#"["Set.Make""#]);
}

#[test]
fn a_class_has_methods_and_a_base() {
    let body = r##"class counter start = object (self)
  inherit base start as super
  val mutable n = init start
  method next = n <- n + 1; self#peek
  method private peek = super#show n
end
let c = new counter 3
let () = c#next
"##;
    let facts = [
        r#""end_line":6,"kind":"class","lang":"ML","params":[],"bases":["base"]"#,
        r#""id":"a.ml:counter.next""#,
        r#"["init",3,null,null,0]"#,
        r#"["a",4,["n"],["n","n"],0]"#,
        r#"["self.peek",4,"a.ml:counter.peek",null,0]"#,
        r#"["super.show",5,null,null,0]"#,
        r#"["counter",7,"a.ml:counter",null,1]"#,
        r#"["c.next",8,null,null,0]"#,
    ];
    both("classes", body, &facts, &[r#"["base",2"#]);
}

#[test]
fn an_extension_holds_code_and_an_attribute_none() {
    let body = r##"let[@inline never] size t = [%expr f [%e quote t]]
let%lwt line = read ()
let load path =
  match%lwt open_file path with
  | file -> close file
  | exception Not_found -> fail [@warning "-8 g h"]
[%%if version >= 5]
{%%sql|m (n)|}
let name = {|k (l) "|}
let pop = [%eta1 Queue.pop]
let ({%p|a|} : {%t|b|}) = o 1
"##;
    let facts = [
        r#"["f",1,null,null,0],["quote",1,null,null,0]"#,
        r#""name":"line","owner":"","file":"a.ml","line":2"#,
        r#"["open_file",4,null,null,0],["close",5,null,null,0]"#,
        r#"{"symbol":"a.ml:pop","events":[["r",10,["n","Queue.pop"]]]"#,
        r#"["o",11,null,null,0]"#,
    ];
    both("extensions", body, &facts, &[r#"["g""#, r#"["inline""#, r#"["version""#, r#"["m",6"#, r#"["k""#, r#"["fail""#]);
}

#[test]
fn an_operator_and_a_keyword_may_be_names() {
    let body = r##"let ( let* ) o f = bind o f
let \#let ?(sep = dash ()) x = x
let twice x =
  let type t = int in
  let open Option in
  let* y = first x in
  y.items.(at y) <- (fun (type a) (z : a list) -> last z)
"##;
    let facts = [
        r#""name":"let*","owner":"","file":"a.ml","line":1,"end_line":1,"kind":"function","lang":"ML","params":["o","f"]"#,
        r#""name":"\\#let""#,
        r#"["dash",2,null,null,0]"#,
        r#""line":5,"module":"Option""#,
        r#"["a",6,["y"],["c",0,0,[["n","x"]]],0]"#,
        r#"["a",7,["y.items"]"#,
        r#"["at",7,null,null,0],["last",7,null,null,0]"#,
    ];
    both("names", body, &facts, &[r#"["int""#, r#"["list""#, r#"["a",7,["a"]"#]);
}

#[test]
fn a_type_calls_nothing() {
    let body = r##"type 'a tree = Leaf | Node of 'a tree * int list [@@deriving show]
and kind = [ `A of string | `B ]
exception Bad of string option
external hash : 'a list -> int = "c_hash" "c_hash_native"
let f (type a) : a tree -> (int -> 'b) = fun t -> walk (t : a tree :> _)
"##;
    let facts = [
        r#""name":"hash","owner":"","file":"a.ml","line":4"#,
        r#""params":["t"]"#,
        r#""calls":[["walk",5,null,null,0]]"#,
    ];
    both("types", body, &facts, &[r#"["int""#, r#"["tree""#, r#"["a""#, r#"["string""#, r#"["list""#]);
}

#[test]
fn an_external_primitive_type_is_a_type_and_does_not_swallow_external_values() {
    let body = r##"type t = external "word"
type 'a u = private external "w1" "w2"
and v = external "w3"
external hash : t -> int = "c_hash"
module type S = sig
  type raw = external "raw_t"
  val read : raw -> int
end
let use_it x =
  let type local_t = external "local" in
  process x
"##;
    let facts = [
        r#""name":"hash","owner":"","file":"a.ml","line":4"#,
        r#""id":"a.ml:S.read","name":"read","owner":"S""#,
        r#""name":"use_it","owner":"","file":"a.ml","line":9"#,
        r#"["process",11,null,null,0]"#,
    ];
    both("external_types", body, &facts, &[r#"["word""#, r#"["w1""#, r#"["raw_t""#, r#"["local""#]);
}

/// Build a multi-file OCaml project and return the graph JSON for `reader`.
fn build_tree(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-ocaml-tree-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    if dir.exists() {
        std::fs::remove_dir_all(&dir).expect("clean stale temp dir");
    }
    for (rel, body) in files {
        let path = dir.join(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent dir");
        }
        std::fs::write(path, body).expect("write sample file");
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

#[test]
fn module_imports_and_qualified_calls_resolve_across_files() {
    let files = [
        ("stdlib.ml", "let invalid_arg msg = msg\n"),
        ("utils.mli", "val helper : int -> int\n"),
        ("utils.ml", "let helper x = x + 1\n"),
        ("iface.mli", "val only_sig : int -> int\n"),
        ("camelCase.ml", "let step x = x + 2\n"),
        ("extra.ml", "let bump x = x + 3\n"),
        (
            "foo.ml",
            "module Sub = struct\n  let inner x = x\nend\nmodule Local = struct\n  let exported x = x\nend\ninclude Local\nmodule Private = struct\n  let hidden x = x\nend\nopen Private\n",
        ),
        ("dir_a/dup.ml", "let collide x = x\n"),
        ("dir_b/dup.ml", "let collide x = x\n"),
        (
            "main.ml",
            r#"open Utils
open Foo.Sub
module C = CamelCase
module E = Stdlib__Extra
module I = Iface
let run x =
  let a = helper x in
  let b = Utils.helper a in
  let c = inner b in
  let d = Foo.exported c in
  let e = C.step d in
  let f = E.bump e in
  let g = Stdlib.Utils.helper f in
  let h = invalid_arg g in
  let _ = Foo.hidden h in
  Dup.collide h
"#,
        ),
    ];
    let audited = build_tree("resolve", &files, None);
    assert!(audited.contains(r#""fallbacks":0"#), "resolve falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build_tree("resolve", &files, Some(reader));
        for expected in [
            r#""file":"main.ml","line":1,"module":"Utils","name":"","alias":"Utils","star":true,"target":"utils.ml""#,
            r#""file":"main.ml","line":2,"module":"Foo.Sub","name":"","alias":"Foo.Sub","star":true,"target":"foo.ml""#,
            r#""file":"main.ml","line":3,"module":"CamelCase","name":"","alias":"C","star":false,"target":"camelCase.ml""#,
            r#""file":"main.ml","line":4,"module":"Stdlib__Extra","name":"","alias":"E","star":false,"target":"extra.ml""#,
            r#""file":"main.ml","line":5,"module":"Iface","name":"","alias":"I","star":false,"target":"iface.mli""#,
            r#"["helper",7,"utils.ml:helper""#,
            r#"["Utils.helper",8,"utils.ml:helper""#,
            r#"["inner",9,"foo.ml:Sub.inner""#,
            r#"["Foo.exported",10,"foo.ml:Local.exported""#,
            r#"["C.step",11,"camelCase.ml:step""#,
            r#"["E.bump",12,"extra.ml:bump""#,
            r#"["Stdlib.Utils.helper",13,"utils.ml:helper""#,
            r#"["invalid_arg",14,"stdlib.ml:invalid_arg""#,
            r#"["Foo.hidden",15,null"#,
            r#"["Dup.collide",16,null"#,
        ] {
            assert!(graph.contains(expected), "{reader} missing {expected} in:\n{graph}");
        }
    }
}
