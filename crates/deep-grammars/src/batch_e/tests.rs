//! Fixtures for `fixtures/longtail2/`: a valid file parses completely with no
//! error node and exactly the listed top-level kinds; a malformed one keeps its
//! root and carries at least one error inside it.
//!
//! The tables are explicit so a fixture added without an expectation fails
//! instead of being skipped, which is the same contract as `tests/longtail.rs`.

use std::fs;
use std::path::{Path, PathBuf};

use crate::deep::syntax::{Language, ERROR};
use crate::deep::tree::{HAS_ERROR, TOKEN};
use crate::deep::{Budget, Workspace};

use super::crystal::CRYSTAL;
use super::d::D;
use super::haskell::HASKELL;
use super::nim::NIM;
use super::ocaml::OCAML;

/// `(language name, static, valid fixtures)`.
fn languages() -> Vec<(&'static str, &'static Language, &'static [(&'static str, &'static str)])> {
    vec![
        ("ocaml", &OCAML, OCAML_VALID),
        ("crystal", &CRYSTAL, CRYSTAL_VALID),
        ("d", &D, D_VALID),
        ("nim", &NIM, NIM_VALID),
        ("haskell", &HASKELL, HASKELL_VALID),

    ]
}

const OCAML_VALID: &[(&str, &str)] = &[
    ("config.ml", "type_definition type_definition let_definition let_definition let_definition let_definition"),
    // An interface is a signature: `val` and `module X : S` are top-level items.
    ("interface.mli", "val_specification val_specification type_definition module_definition"),
    ("scan.ml", "module_type_definition module_definition class_definition"),
    ("server.ml", "open_statement module_definition external_definition let_definition let_definition"),
];

const D_VALID: &[(&str, &str)] = &[
    ("attributes.d", "module_declaration import_declaration aggregate_definition expression_statement"),
    ("build.d", "module_declaration import_declaration import_declaration import_declaration enum_definition aggregate_definition expression_statement expression_statement"),
    ("scanner.d", "module_declaration import_declaration import_declaration expression_statement expression_statement aggregate_definition aggregate_definition expression_statement expression_statement"),
    ("server.d", "module_declaration import_declaration aggregate_definition expression_statement"),
];

const CRYSTAL_VALID: &[(&str, &str)] = &[
    ("lib_constants.cr", "lib_definition"),
    ("scanner.cr", "require_statement module_definition"),
    ("server.cr", "require_statement module_definition expression_statement expression_statement expression_statement expression_statement"),
    ("store.cr", "require_statement module_definition lib_definition expression_statement expression_statement expression_statement expression_statement"),
];

const NIM_VALID: &[(&str, &str)] = &[
    ("scanner.nim", "import_statement import_statement type_section const_section routine_definition routine_definition routine_definition routine_definition"),
    ("server.nim", "import_statement import_statement from_statement include_statement type_section const_section var_section routine_definition routine_definition routine_definition routine_definition when_statement"),
    ("store.nim", "import_statement import_statement type_section routine_definition routine_definition routine_definition routine_definition routine_definition block_statement try_statement"),
];

const HASKELL_VALID: &[(&str, &str)] = &[
    ("Main.hs", "module_header import_declaration import_declaration import_declaration data_declaration newtype_declaration type_declaration class_declaration instance_declaration equation equation equation equation"),
    ("Scan.hs", "module_header import_declaration import_declaration data_declaration equation equation equation equation equation equation equation equation"),
    ("Server.hs", "module_header import_declaration import_declaration data_declaration equation equation equation equation equation equation equation equation equation equation equation equation"),
];

/// `(file, language name, top-level kinds)` for every malformed fixture.
const MALFORMED: &[(&str, &str, &str)] = &[
    ("crystal_broken.cr", "crystal", "require_statement class_definition class_definition"),
    ("d_broken.d", "d", "module_declaration aggregate_definition expression_statement"),
    ("haskell_broken.hs", "haskell", "module_header import_declaration data_declaration equation equation equation equation"),
    ("nim_broken.nim", "nim", "import_statement type_section routine_definition routine_definition"),
    ("ocaml_broken.ml", "ocaml", "type_definition let_definition let_definition"),

];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/longtail2")
}

fn files_in(folder: &str) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(fixtures().join(folder))
        .unwrap_or_else(|error| panic!("fixtures/longtail2/{folder}: {error}"))
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

struct Parsed {
    complete: bool,
    root: &'static str,
    errors: usize,
    top: Vec<&'static str>,
    nested_errors: usize,
}

fn parse(language: &'static Language, src: &[u8]) -> Parsed {
    let mut workspace = Workspace::default();
    let outcome = workspace
        .parse(src, language, &Budget::default())
        .unwrap_or_else(|_| panic!("{}: input too large", language.name));
    let nodes = &workspace.tree.nodes;
    let is_error = |index: usize| nodes[index].kind == ERROR || nodes[index].flags & HAS_ERROR != 0 && nodes[index].flags & TOKEN != 0;
    let top = workspace
        .tree
        .children(0)
        .map(|child| &nodes[child as usize])
        .filter(|node| node.flags & TOKEN == 0)
        .map(|node| language.name(node.kind))
        .collect();
    Parsed {
        complete: outcome.complete(),
        root: language.name(workspace.tree.root().kind),
        errors: (0..nodes.len()).filter(|&index| is_error(index)).count(),
        top,
        nested_errors: (1..nodes.len()).filter(|&index| is_error(index)).count(),
    }
}

fn check_valid(folder: &str, language: &'static Language, table: &[(&str, &str)]) {
    let on_disk = files_in(folder);
    let listed: Vec<String> = table.iter().map(|(name, _)| (*name).to_string()).collect();
    assert_eq!(on_disk, listed, "fixtures/longtail2/{folder}: the table and the directory disagree");
    assert!(table.len() >= 3, "fixtures/longtail2/{folder}: at least three valid files");
    for (name, top) in table {
        let path = fixtures().join(folder).join(name);
        let src = fs::read(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        assert!(!src.is_empty(), "{name}: an empty fixture proves nothing");
        let result = parse(language, &src);
        assert!(result.complete, "{name}: the parse did not finish");
        assert_eq!(result.root, language.name(language.root), "{name}: the root's kind changed");
        assert_eq!(result.errors, 0, "{name}: {} error nodes in a valid file:\n{}", result.errors, se(&path, language));
        assert_eq!(result.top, top.split_whitespace().collect::<Vec<_>>(), "{name}: top-level kinds");
        assert!(!result.top.is_empty(), "{name}: the tree has no top-level node");
    }
}

/// The tree as an S-expression, for the failure messages.
fn se(path: &Path, language: &'static Language) -> String {
    let src = fs::read(path).unwrap();
    let mut workspace = Workspace::default();
    workspace.parse(&src, language, &Budget::default()).unwrap();
    workspace.tree.sexp(language, true)
}

#[test]
fn longtail2_valid_fixtures_parse_cleanly() {
    for (folder, language, table) in languages() {
        check_valid(folder, language, table);
    }
}

#[test]
fn longtail2_malformed_fixtures_keep_the_root() {
    let on_disk = files_in("malformed");
    let listed: Vec<String> = MALFORMED.iter().map(|(name, _, _)| (*name).to_string()).collect();
    assert_eq!(on_disk, listed, "fixtures/longtail2/malformed: the table and the directory disagree");
    for (name, language, top) in MALFORMED {
        let language = languages()
            .into_iter()
            .map(|(_, language, _)| language)
            .find(|candidate| candidate.name == *language)
            .unwrap_or_else(|| panic!("{name}: unknown language {language}"));
        let path = fixtures().join("malformed").join(name);
        let src = fs::read(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
        let result = parse(language, &src);
        assert!(result.complete, "{name}: a malformed file must still produce a tree");
        assert_eq!(result.root, language.name(language.root), "{name}: the root did not survive");
        assert!(result.nested_errors > 0, "{name}: no error inside the root:\n{}", se(&path, language));
        assert_eq!(result.top, top.split_whitespace().collect::<Vec<_>>(), "{name}: top-level kinds");
    }
}

/// The tokens the grammar sees: trivia and layout-only bytes dropped.
fn significant(language: &'static Language, src: &str) -> Vec<&'static str> {
    let mut workspace = Workspace::default();
    workspace.parse(src.as_bytes(), language, &Budget::default()).unwrap_or_else(|_| panic!("{}: too large", language.name));
    (0..workspace.tokens.len())
        .filter(|&at| !language.is_trivia(workspace.tokens.kind[at]))
        .map(|at| language.name(workspace.tokens.kind[at]))
        .collect()
}

/// Every token, trivia included, by kind name.
fn all_tokens(language: &'static Language, src: &str) -> Vec<&'static str> {
    let mut workspace = Workspace::default();
    workspace.parse(src.as_bytes(), language, &Budget::default()).unwrap_or_else(|_| panic!("{}: too large", language.name));
    (0..workspace.tokens.len()).map(|at| language.name(workspace.tokens.kind[at])).collect()
}

#[test]
fn ocaml_lexes_comments_strings_characters_and_type_variables() {
    assert_eq!(
        significant(&OCAML, "let s = \"a\\n\" and c = 'x' and t : 'a list = []"),
        [
            "let", "identifier", "=", "string", "and", "identifier", "=", "char", "and", "identifier",
            ":", "type_variable", "identifier", "=", "[", "]"
        ]
    );
    assert_eq!(
        significant(&OCAML, "(* outer (* inner *) still *) 0x1F 1_000 3.5e-2"),
        ["number", "number", "number"]
    );
    assert_eq!(all_tokens(&OCAML, "x (* note *)"), ["identifier", "whitespace", "comment"]);
}

#[test]
fn ocaml_lexes_attributes_extensions_and_literal_forms() {
    // Attributes and `let%name` are trivia; the code in `[%e ...]` is cut like
    // any other; a quoted string has no escapes; `'\''` is one character.
    assert_eq!(
        significant(
            &OCAML,
            r#"let[@inline] f x = x [@@ocaml.warning "-3"] [@@@alert a "]"] let%lwt y = [%e [z]] in {id|a "b|} |id} 1. 2.e3 0x1p-3 3L '\'' 'é'"#,
        ),
        [
            "let", "identifier", "identifier", "=", "identifier", "let", "identifier", "=", "[", "extension_name",
            "[", "identifier", "]", "]", "in", "string", "number", "number", "number", "number", "char", "char"
        ]
    );
}

#[test]
fn ocaml_reads_operator_runs_by_their_first_byte() {
    assert_eq!(
        significant(&OCAML, "a >>= b |> c @@ d *. e ** f lsl g +. h - i ~-j !k != l := m <- n || o |] .."),
        [
            "identifier", "infix_operator", "identifier", "infix_operator", "identifier", "concat_operator", "identifier",
            "multiplicative_operator", "identifier", "**", "identifier", "lsl", "identifier", "+.", "identifier", "-",
            "identifier", "prefix_operator", "identifier", "!", "identifier", "!=", "identifier", ":=", "identifier",
            "<-", "identifier", "||", "identifier", "|]", ".."
        ]
    );
    let src = "let ( >>= ) m f = bind m f\n\
               let ( let* ) = ( >>= )\n\
               let run x = x >>= fun y -> f y |> g @@ h (a *. 2.) ** 3.\n\
               let total r = !r + ~-1 + List.fold_left ( + ) 0 [ 1; 2 ]\n\
               let main = let* v = run 1 in v\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in operator expressions");
}

#[test]
fn ocaml_reads_labels_in_arguments_parameters_and_types() {
    assert_eq!(
        significant(&OCAML, "f ~x ~y:1 ?z ?w:2 ~-3 ?-4"),
        [
            "identifier", "~", "identifier", "label", "number", "?", "identifier", "optional_label", "number",
            "prefix_operator", "number", "prefix_operator", "number"
        ]
    );
    let src = "val wait : ?mutex:Mutex.t -> f:(int -> 'a) -> 'a t\n\
               let protect ~(finally : unit -> unit) ?(retries = 3) ?limit:(n = 1) ~f work = work ()\n\
               let run = protect ~finally:(fun () -> ()) ?retries ~f:g ~limit:2 work\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes around labels");
}

#[test]
fn ocaml_reads_type_parameters_manifests_and_constructor_forms() {
    let src = "type (+'a, !'b) t = ('a, 'b) Result.t\n\
               type fpclass = Stdlib.fpclass =\n  | FP_normal\n  | FP_zero\n\
               type engine_id = ..\n\
               type M.tag += Paused\n\
               type 'a mode = Input : input mode | Output : output mode\n\
               type 'a l = 'a list = [] | (::) of 'a * 'a l\n\
               type e = [`Retry of int | `Fatal] and p = private int\n\
               type r = { f : 'a. 'a -> 'a; g : < get : int; .. > }\n\
               val copy : (< .. > as 'a) -> 'a\n\
               exception Undefined = Lazy.Undefined\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in type definitions");
}

#[test]
fn ocaml_reads_signatures_functors_and_module_constraints() {
    let src = "open! Stdlib\n\
               module Make (Ord : OrderedType) : S with type elt = Ord.t = struct type elt = Ord.t end\n\
               module E : sig\n  type t\n  exception Closed\n  module Infix : sig val ( >>= ) : t -> t end\n\
               include module type of struct include Lwt end\nend = struct type t = int end\n\
               module M = Map.Make (struct type t = int let compare = compare end)\n\
               module rec A : sig type t end = struct type t = int end and B : S = B0\n\
               module F = functor (X : S) () -> struct include X end\n\
               include S with type t := t and module N = P\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in module items");
}

#[test]
fn ocaml_reads_or_tuple_alias_and_exception_patterns() {
    let src = "let f = function\n\
               | Some {state = St_on _} | None -> ()\n\
               | Lwt.Return x -> x\n\
               | hd :: tl as l -> l\n\
               | `Retry a', `Retry b' -> a'\n\
               | 'a' .. 'z' | '_' -> 1\n\
               | -1 -> 0\n\
               | { M.content = x; next; _ } -> x\n\
               | exception Not_found -> ()\n\
               let event, push = create ()\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in patterns");
}

#[test]
fn ocaml_reads_tuples_local_bindings_coercions_and_paths() {
    let src = "let make sx = if sx > 0 then begin\n  for x = 0 to sx do set x done;\nend; begin end\n\
               let a = 1 lsr 3 and b = 2\n\
               let f () =\n  let open Lwt.Infix in\n  let module M = Map.Make (String) in\n\
               let exception Found of int in\n  let c = (Obj.obj (Obj.field b 0) : unit -> 'arg) in\n\
               let r = { r with M.x = 1; y } and p = (module M : S) and q = (x :> t) in\n\
               try M.Filter.run e with exn when M.Filter.run exn -> obj#m (new c) a, b\n\
               let rec under : type u c. (u, c) p -> u = fun (type a) p -> p\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in expressions");
}

#[test]
fn ocaml_reads_classes_class_types_and_first_class_modules() {
    let src = "class type ['a] push = object\n  inherit abstract\n  method size : int\n  method set : 'a. 'a -> unit\nend\n\
               class virtual base ?(limit = 3) () = object (self : 'self)\n  inherit parent limit as super\n\
               \x20 val mutable count = 0\n  method virtual private clean : unit\n  method! run x = self#go x; count <- x\n\
               \x20 method private virtual stop : unit -> unit\nend\nand other = base ()\n\
               class mapper : ?depth:int -> unit -> object method depth : int end\n\
               type flag = bool = false | true\n\
               type 'a key = (module ID with type t = 'a)\n\
               let same (type a) ((module A) : a key) (module B : ID) = let p'' = A.id in p''\n\
               type table = int Map.Make(Ord).t\n\
               let later = lazy begin run 1 begin fun () -> () end end\n";
    let result = parse(&OCAML, src.as_bytes());
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in classes");
}

#[test]
fn d_lexes_every_string_form_and_both_block_comments() {
    assert_eq!(significant(&D, "f(\"x\", r\"c:\\temp\", `raw`, 'c', x\"0a\"c)"), ["identifier", "call_open", "string", ",", "string", ",", "string", ",", "constant", ",", "string", "call_close"]);
    assert_eq!(significant(&D, "f(q\"(a (b) \")\", q\"END\n\"a\nEND\", q{ g(\"}\"); })"), ["identifier", "call_open", "string", ",", "string", ",", "string", "call_close"]);
    assert_eq!(significant(&D, "/+ outer /+ inner +/ still +/ 0x1Fu 1_000.5f"), ["constant", "constant"]);
    assert_eq!(all_tokens(&D, "x // note"), ["identifier", "whitespace", "comment"]);
    assert_eq!(all_tokens(&D, "x\n__EOF__\n\"a"), ["identifier", "whitespace", "comment"]);
}

#[test]
fn d_tells_a_declaration_from_an_expression() {
    assert_eq!(significant(&D, "int a;"), ["constant", "typed_name", ";"]);
    assert_eq!(significant(&D, "auto a = b;"), ["attribute", "declared_name", "assignment_operator", "identifier", ";"]);
    assert_eq!(significant(&D, "a * b;")[1..], ["postfix_operator", "typed_name", ";"]);
    assert_eq!(significant(&D, "x = a * b;")[3..], ["multiplicative_operator", "identifier", ";"]);
    assert_eq!(significant(&D, "void f() { this(a); }")[1..4], ["typed_routine_name", "params_open", "params_close"]);
    assert_eq!(significant(&D, "public import a;"), ["import", "identifier", ";"]);
}

#[test]
fn d_parses_every_construct_without_errors() {
    for src in [
        "module a.b;\nimport c, d = e.f : g, h = i;\npublic import j;\n",
        "struct A(T, int n = 1) if (n > 0) { T a; int[n] b = [1, 2]; alias a this; this(this) {} ~this() {} }\n",
        "class A : B!int, C.D { invariant { a(); } abstract int f(); final @property int g() const pure => 1; }\n",
        "enum { a = 1, b }\nenum A : int { a, @(1) b = c(2), }\nenum a = 1;\nenum int b = 2, c = 3;\n",
        "T f(T)(T a, lazy int b = 1, int[] c...) if (is(T : int)) in (a > 0) in { b(); } out (r; r > 0) out (r) { } do { return a; }\n",
        "alias A = B!(int, \"a\");\nalias int C;\nalias f = (a, b) => a + b;\nalias F = int function(int) pure;\n",
        "version (A) { int a; } else version (B) int b; else { }\ndebug (1) a(); else b();\nversion = C;\n",
        "static if (is(T == int)) { } else static if (a) int b; else { }\nstatic foreach (i; 0 .. 3) mixin(\"a\" ~ i);\n",
        "mixin template A() { }\nmixin A!() b;\nmixin(\"int a;\");\n",
        "extern (C) @nogc nothrow: int f();\nprivate { int a; }\n@safe unittest { }\n",
        "void f() { for (int i = 0, j; i < 3; i++, ++j) { } foreach_reverse (i, ref a; b) c; while (a) { } do a(); while (b); }\n",
        "void f() { switch (a) { case 1, 2: b(); break; case 3: .. case 4: goto case; default: } final switch (a) with (B) { case c: } }\n",
        "void f() { try a(); catch (B c) { } catch (D) e(); finally { } scope (exit) a(); throw new A(1); }\n",
        "void f() { if (auto a = b) c(); else if (const d = e) { } synchronized (a) { } a: while (1) break a; asm { nop; } }\n",
        "auto a = b ? c : d ? e : f, g = !h in i, j = k !is null, l = m ^^ -n;\n",
        "auto a = cast(const int*) b, c = &d.e, f = new int[](3), g = new A!int(1), h = new class (1) B { int a; };\n",
        "auto a = [1: \"b\", 2: \"c\"], d = b[1 .. $], e = b[], f = c!d!(e)(g).h;\nA b = {c: 1, d: [2]};\n",
        "auto a = map!(a => a + 1)(b), c = d!((e) { return e; }), f = delegate int(int a) @safe { return a; }, g = { h(); };\n",
        "int* a; int[string] b; const(char)[] c; int function(int) d; typeof(a) e; .f.g h; A!(int)[2]* i;\n",
        "auto a = __traits(compiles, { b; }), c = typeid(int), d = import(\"e\"), f = is(typeof(a)), g = 1.0.max;\n",
    ] {
        let result = parse(&D, src.as_bytes());
        assert!(result.complete, "the parse of {src} did not finish");
        assert_eq!(result.errors, 0, "error nodes in {src}");
    }
}

#[test]
fn crystal_lexes_interpolation_symbols_and_regexes() {
    assert_eq!(
        significant(&CRYSTAL, "name = \"a#{b}c\"; sym = :ready; re = /ab+c/;"),
        [
            "identifier", "assignment_operator", "string_open", "string_text", "#{", "identifier", "field_close",
            "string_text", "string_close", ";", "identifier", "assignment_operator", "symbol", ";", "identifier",
            "assignment_operator", "regex", ";"
        ]
    );
    assert_eq!(significant(&CRYSTAL, "@count += 1; @@all = @count"), ["instance_variable", "assignment_operator", "number", ";", "class_variable", "assignment_operator", "instance_variable"]);
    assert_eq!(significant(&CRYSTAL, "%w[one two] 'single'"), ["string", "string"]);
}

#[test]
fn nim_lexes_pragmas_triple_strings_and_backtick_names() {
    assert_eq!(significant(&NIM, "proc f() {.inline.} = discard"), ["routine", "identifier", "params_open", "params_close", "{.", "identifier", ".}", "body_equals", "discard"]);
    assert_eq!(significant(&NIM, "let s = \"\"\"a\nb\"\"\""), ["let", "identifier", "=", "string"]);
    assert_eq!(significant(&NIM, "let r = r\"c:\\temp\"  # note"), ["let", "identifier", "=", "string"]);
    assert_eq!(significant(&NIM, "proc `+`(a, b: int)"), ["routine", "identifier", "params_open", "identifier", ",", "identifier", ":", "identifier", "params_close"]);
}

#[test]
fn nim_reads_layout_and_spaces_as_tokens() {
    assert_eq!(significant(&NIM, "if a:\n  b c, d\nelse: e"), ["if", "identifier", "then_colon", "indent", "identifier", "argument_space", "identifier", "argument_comma", "identifier", "dedent", "else", "then_colon", "identifier"]);
    assert_eq!(significant(&NIM, "f(proc () =\n  g()\n)"), ["identifier", "call_open", "routine", "params_open", "params_close", "body_equals", "indent", "identifier", "call_open", "call_close", "dedent", "call_close"]);
}

#[test]
fn nim_parses_every_construct_without_errors() {
    for src in [
        "let x = if a: 1 elif b: 2 else: 3\n",
        "let x = case a\n  of 1, 2: \"b\"\n  of 3 .. 4: c(1)\n  else: d\n",
        "let x = try: f() except ValueError: 2 finally: g()\n",
        "let x = block:\n  f()\n  1\n",
        "f(a, proc (x: int): int =\n  let y = x\n  y + 1\n, b)\n",
        "f(if a: b else: c, when d: e else: g)\n",
        "type\n  A* {.pure.} = ref object of B\n    x*, y: int\n    case k: K\n    of a, b:\n      z: int = 3\n    else: discard\n",
        "type\n  E = enum\n    a = 1, b\n    c\n  T = tuple[a: int, b: string]\n  P = proc (a: int): int {.closure.}\n",
        "type C = concept x, y\n  x < y is bool\n",
        "template `[]=`*[T](a: var A[T], i: int, v: T) = a.b[i] = v\n",
        "macro m(a: static[int], b: varargs[untyped]): untyped =\n  quote do:\n    `a` + 1\n",
        "iterator i*(a: A): (int, string) {.inline.} =\n  for k, (x, y) in a.pairs: yield (k, x)\n",
        "import std/[a, b as c], ../d except e\nfrom f/g import h, i\ninclude j\nexport a, b.c\n",
        "echo a, b c, -d, @[1, 2], &e\nfoo.bar: baz\nx.y z do (a: int) -> int:\n  a\n",
        "let (a, b) = (1, {c: 2, d: 3})\nvar e {.threadvar.}, g: set[char] = {'a' .. 'z', '\\''}\n",
        "when defined(a) and not b:\n  discard\nelif c: discard\nelse:\n  {.push raises: [].}\n",
        "x = a and\n  b or\n  c\ny = f(a,\nb)\nz = a\n  .b()\n  .c\n",
        "a.b[c].d += e.f shl 0xFF'u8\ncast[ptr int](addr a)[] = 1e-3\n",
        "#[ a #[ b ]# c ]#\nproc f() = ##[ d ]##\n  ## e\n  discard\n",
        "asm \"\"\"\n  nop\n\"\"\"\nstatic: f()\ndefer: g()\ntry: a() except: b()\n",
    ] {
        let result = parse(&NIM, src.as_bytes());
        assert!(result.complete, "incomplete parse: {src:?}");
        assert_eq!(result.errors, 0, "error nodes in {src:?}");
    }
}

#[test]
fn haskell_parses_default_strict_forall_deriving_instance_and_gadt() {
    for src in [
        "class C a where\n    default m :: a -> Int\n    m = bar\n",
        "data P a = !a :+ !a deriving (Eq)\n",
        "f :: forall a. a -> a\nf x = x\n",
        "deriving instance Show T\n",
        "pattern P x = MkP x\n",
        "data T a where\n    MkT :: Int -> T Int\n",
    ] {
        let result = parse(&HASKELL, src.as_bytes());
        assert!(result.complete, "incomplete parse: {src:?}");
        assert_eq!(result.errors, 0, "error nodes in {src:?}");
    }
}

#[test]
fn haskell_lexes_operator_runs_and_nested_comments() {
    assert_eq!(
        significant(&HASKELL, "f = a >>= b <*> c"),
        ["variable", "=", "variable", "operator", "variable", "operator", "variable"]
    );
    assert_eq!(significant(&HASKELL, "{- a {- b -} c -}\nx = 'q'"), ["variable", "=", "constant"]);
    assert_eq!(significant(&HASKELL, "Data.List.sort xs"), ["variable", "variable"]);
    assert_eq!(all_tokens(&HASKELL, "-- note"), ["comment"]);
}

#[test]
fn haskell_reads_list_comprehensions() {
    let result = parse(&HASKELL, b"module A where\n\nf xs = [g x | x <- xs, x > 0]\n\ng x = x\n");
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in a list comprehension");
    let result = parse(&HASKELL, b"module A where\n\nf xss = [[y | y <- ys] | ys <- xss]\n");
    assert!(result.complete, "the parse did not finish");
    assert_eq!(result.errors, 0, "error nodes in a nested list comprehension");
}

/// Prints the top-level kinds of every fixture, so a new fixture's row can be
/// written from what the grammar actually produced rather than guessed.
#[test]
#[ignore]
fn dump_top_level_kinds() {
    for (folder, language, _) in languages() {
        for name in files_in(folder) {
            let path = fixtures().join(folder).join(&name);
            let src = fs::read(&path).unwrap();
            let result = parse(language, &src);
            println!("{folder}/{name}: complete={} errors={} top={}", result.complete, result.errors, result.top.join(" "));
        }
    }
    for (name, language, _) in MALFORMED {
        let language = languages().into_iter().map(|(_, language, _)| language).find(|candidate| candidate.name == *language).unwrap();
        let path = fixtures().join("malformed").join(name);
        let src = fs::read(&path).unwrap();
        let result = parse(language, &src);
        println!("malformed/{name}: complete={} nested_errors={} top={}", result.complete, result.nested_errors, result.top.join(" "));
    }
}

#[test]
#[ignore]
fn dump_sexp() {
    let name = std::env::var("FIXTURE").unwrap();
    let folder = std::env::var("FOLDER").unwrap();
    let language = languages().into_iter().find(|(f, _, _)| *f == folder).unwrap().1;
    println!("{}", se(&fixtures().join(folder).join(name), language));
}

#[test]
#[ignore]
fn probe() {
    let src = std::env::var("SRC").unwrap();
    let name = std::env::var("LANG").unwrap_or_else(|_| "ocaml".to_string());
    let language = languages().into_iter().find(|(f, _, _)| *f == name).unwrap().1;
    let mut workspace = Workspace::default();
    workspace.parse(src.as_bytes(), language, &Budget::default()).unwrap();
    println!("{}", workspace.tree.sexp(language, true));
}

/// One line per shape that `crystal_tokens` tells apart, none of which may
/// leave an error node.
#[test]
fn crystal_statements_parse_cleanly() {
    let lines = [
        "getter def : Def, name = 1",
        "puts [1], -a, *b, &.size",
        "a [1] if b rescue c",
        "x = if a then b else c end",
        "x = a ? b : c ? {1, 2} : d",
        "foo.map { |(a, b), *c| a.b &+ 1 }.each do |x, i| p x end",
        "f = ->(x : Int32*, y = 1) : Nil { p x }",
        "f = ->Foo.bar(Int32)",
        "{a: 1, \"b\": [] of Int32 | Nil, c => {} of A => B}",
        "def self.f(@a : A(B), *, b c : D? = nil, **d, &e : A -> B) : C forall A, B; end",
        "private abstract def f(x) : Int32",
        "a, @b, c.d, e[1] = f, g",
        "p <<-ONE, <<-'TWO'.b\n #{a}\n ONE\n #{b}\n TWO",
        "return a, b unless %w(a b).any?(&.==(/a#{b} c/i))",
        "with a yield b, c",
        "@[Link(\"a\")] lib LibA; fun f = g(x : Int32, ...) : Void*; X = 1; end",
        "case {a, b} when {1, .odd?}, C then d else e end",
        "{% if a %} def {{b.id}}_c=(d); end {% else %} {{e}} {% end %}",
        "x = {% if a %} 1 {% else %} 2 {% end %}",
        "a.as(B).c = d.is_a? E && !f",
        "begin; a; rescue e : A | B; b; else c; ensure d; end while e",
    ];
    for line in lines {
        let result = parse(&CRYSTAL, line.as_bytes());
        assert!(result.complete, "{line}: the parse did not finish");
        assert_eq!(result.errors, 0, "{line}: error nodes");
    }
}
