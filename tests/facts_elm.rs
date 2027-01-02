//! Elm facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_elm`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-elm-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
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
    all(name, &[("a.elm", body)], facts, absent);
}

#[test]
fn a_module_shows_the_types_and_functions_it_exposes() {
    let body = r##"port module Main exposing (Msg(..), view, (|=))
{-| Not code: f x = y {- nor this -} `g` (h) -}
port save : String -> Cmd msg
type alias Model = { name : String, user : { r | id : Time.Posix } }
type Msg a
    = Saved String (Result Http.Error a)
    | Nope
infix left 5 (|=) = keeper
(=>) : a -> b -> ( a, b )
(=>) a b = ( a, b )
view model = model.user.id
"##;
    let facts = [
        r#""name":"save","owner":"","file":"a.elm","line":3,"end_line":3,"kind":"function","lang":"ELM","params":[]}"#,
        r#""name":"Model","owner":"","file":"a.elm","line":4,"end_line":4,"kind":"class","lang":"ELM","params":[]}"#,
        r#""name":"Msg","owner":"","file":"a.elm","line":5,"end_line":7,"kind":"class","lang":"ELM","params":[],"visibility":"public"}"#,
        r#""name":"Saved","owner":"","file":"a.elm","line":6,"end_line":6,"kind":"function","lang":"ELM","params":["_","_"],"visibility":"public"}"#,
        r#""name":"|=","owner":"","file":"a.elm","line":8"#,
        r#""name":"=>","owner":"","file":"a.elm","line":10,"end_line":10,"kind":"function","lang":"ELM","params":["a","b"]}"#,
        r#"["keeper",8,null,null,0]"#,
        r#"["r",11,["n","model.user.id"]]"#,
    ];
    both("module", body, &facts, &[r#"["Result""#, r#"["Cmd""#, r#"["g""#, r#"["String""#, "Posix"]);
}

#[test]
fn pipes_and_compositions_are_calls() {
    let body = r##"module A exposing (..)
piped x = x |> f 1 |> g
handed x = f 1 <| g x
composed x = x |> (f 1 >> g)
field x = (get x).inner.deep
record x = { x | a = f x, b = [ 1, -2 ] }
text x =
    """a "quoted" { "foo": (bar) }""" |> f x
"##;
    let facts = [
        r#"["r",2,["c",0,0,[["c",1,0,[0,["n","x"]]]]]]"#,
        r#"["r",3,["c",0,0,[0,["c",1,0,[["n","x"]]]]]]"#,
        r#"["r",4,["c",0,0,[["c",1,0,[0,["n","x"]]]]]]"#,
        r#"["get",5,null,null,0]"#,
        r#"["f",6,null,null,0]"#,
        r#"["f",8,null,null,0]"#,
    ];
    both("pipes", body, &facts, &[r#"["|>""#, r#"["foo""#, r#"["bar""#, r#"["get.inner""#]);
}

#[test]
fn a_branch_binds_the_names_of_its_pattern() {
    let body = r##"module A exposing (..)
update msg ({ name } as model) =
    let
        ( first, rest ) = split name
        go : Int -> Int
        go n =
            if n > 1 then go (n - 1)
            else if n < 0 then stop n
            else n
    in
    case msg of
        Saved s (Ok n) ->
            f (\t -> g t) s
        x :: _ -> let y = x in h y
        'a' -> go first
"##;
    let facts = [
        r#""name":"go","owner":"","file":"a.elm","line":6,"end_line":9,"kind":"function","lang":"ELM","params":["n"]"#,
        r#"["a",4,["first","rest"],["c",0,0,[["n","name"]]],0]"#,
        r#"["x",7,["n","n"]],["b"],["e"],["x",8,["n","n"]],["e"],["f"],["j"]"#,
        r#"["a",12,["s","n"],["n","msg"],0]"#,
        r#"["a",14,["x"],["n","msg"],0],["a",14,["y"],["n","x"],0]"#,
        r#"["go",7,"a.elm:go",null,0],["stop",8,null,null,0]"#,
        r#"["go",15,"a.elm:go",null,0]"#,
    ];
    both("branches", body, &facts, &[r#"["Ok""#, r#"["Saved""#, r#"["Int""#]);
}

#[test]
fn a_name_is_found_through_the_import_that_shows_it() {
    let files = [
        ("Main.elm", "module Main exposing (main)
import Data.User as User exposing (User, name)
import Data.Items exposing (..)
import Other as Many
import More as Many
main = show (User.fresh 1) |> name |> User.wrap (count 1) |> Many.join
keep = Admin (List.map name [])
text = String.join 1
"),
        ("Data/User.elm", "module Data.User exposing (User(..), fresh, name, wrap)
type User = Admin Int | Guest
fresh x = Admin x
name u = u
wrap n u = u
"),
        ("Data/Items.elm", "module Data.Items exposing (show)\nimport More as String\ncount n = n\nshow u = u\n"),
        ("Other.elm", "module Other exposing (..)\nsplit a = a\n"),
        ("More.elm", "module More exposing (..)\njoin a = a\n"),
    ];
    // `Data.Items` keeps `count`, and `Admin` is not among the names that
    // `exposing (User)` shows. What `Data.Items` calls `String` is its own affair.
    let facts = [
        r#"["Many.join",6,"More.elm:join",null,0]"#,
        r#"["User.wrap",6,"Data/User.elm:wrap",null,0]"#,
        r#"["count",6,null,null,0]"#,
        r#"["name",6,"Data/User.elm:name",null,0]"#,
        r#"["show",6,"Data/Items.elm:show",null,0]"#,
        r#"["User.fresh",6,"Data/User.elm:fresh",null,0]"#,
        r#"["Admin",7,null,null,0]"#,
        r#"["String.join",8,null,null,0]"#,
    ];
    all("imports", &files, &facts, &[]);
}

#[test]
fn default_imports_resolve_without_explicit_import() {
    let files = [
        (
            "src/Main.elm",
            "module Main exposing (main)
main x =
    let
        a = List.map identity x
        b = String.fromInt (Tuple.first ( 1, 2 ))
        c = Maybe.withDefault 0 (Just 1)
        d = Ok (Err Nothing)
        e = Cmd.none
        f = Platform.Sub.batch []
        g = not True
        h = secret 1
    in
    ( a, b, c, d, e, f, g, h )
",
        ),
        (
            "src/Shadow.elm",
            "module Shadow exposing (run)
import Custom as String
not x = x
run x = String.fromInt (not x)
",
        ),
        (
            "src/Custom.elm",
            "module Custom exposing (fromInt)
fromInt x = x
",
        ),
        (
            "src/Basics.elm",
            "module Basics exposing (identity, not)
identity x = x
not b = b
secret x = x
",
        ),
        (
            "src/List.elm",
            "module List exposing (List, map)
type List a = List a
map f xs = xs
",
        ),
        (
            "src/Maybe.elm",
            "module Maybe exposing (Maybe(..), withDefault)
type Maybe a = Just a | Nothing
withDefault d m = d
",
        ),
        (
            "src/Result.elm",
            "module Result exposing (Result(..))
type Result e v = Ok v | Err e
",
        ),
        (
            "src/String.elm",
            "module String exposing (String, fromInt)
type String = String
fromInt n = n
",
        ),
        (
            "src/Tuple.elm",
            "module Tuple exposing (first)
first p = p
",
        ),
        (
            "src/Platform/Cmd.elm",
            "module Platform.Cmd exposing (Cmd, none)
type Cmd msg = Cmd
none = Cmd
",
        ),
        (
            "src/Platform/Sub.elm",
            "module Platform.Sub exposing (Sub, batch)
type Sub msg = Sub
batch xs = xs
",
        ),
    ];
    let facts = [
        r#"["List.map",4,"src/List.elm:map",null,0]"#,
        r#"["identity",4,"src/Basics.elm:identity",null,0]"#,
        r#"["String.fromInt",5,"src/String.elm:fromInt",null,0]"#,
        r#"["Tuple.first",5,"src/Tuple.elm:first",null,0]"#,
        r#"["Maybe.withDefault",6,"src/Maybe.elm:withDefault",null,0]"#,
        r#"["Just",6,"src/Maybe.elm:Just",null,0]"#,
        r#"["Ok",7,"src/Result.elm:Ok",null,0]"#,
        r#"["Err",7,"src/Result.elm:Err",null,0]"#,
        r#"["Nothing",7,"src/Maybe.elm:Nothing",null,0]"#,
        r#"["Cmd.none",8,"src/Platform/Cmd.elm:none",null,0]"#,
        r#"["Platform.Sub.batch",9,"src/Platform/Sub.elm:batch",null,0]"#,
        r#"["not",10,"src/Basics.elm:not",null,0]"#,
        r#"["secret",11,null,null,0]"#,
        // Explicit import and local definition shadow default imports.
        r#"["String.fromInt",4,"src/Custom.elm:fromInt",null,0]"#,
        r#"["not",4,"src/Shadow.elm:not",null,0]"#,
    ];
    all("default_imports", &files, &facts, &[]);
}

#[test]
fn elm_parameter_names_like_fn_and_func_are_not_keyword_calls() {
    let body = "module A exposing (apply)
apply fn func x = fn (func x)
";
    let audited = build("keyword_calls", &[("a.elm", body)], None);
    assert!(audited.contains(r#""fallbacks":0"#), "unexpected fallback:\n{audited}");
    assert!(audited.contains(r#""keyword_call":0"#), "unexpected keyword_call:\n{audited}");
}

#[test]
fn parenthesized_builtin_operators_and_custom_dot_operators() {
    let files = [
        (
            "src/Parser.elm",
            "module Parser exposing ((|=), (|.), keeper, ignorer, succeed)
infix left 5 (|=) = keeper
infix left 6 (|.) = ignorer
keeper a b = map2 (<|) a b
ignorer = (|.)
succeed x = x
map2 f a b = f a b
",
        ),
        (
            "src/Main.elm",
            "module Main exposing (parse)
import Parser exposing ((|=), (|.), succeed)

parse a b =
    succeed 1
        |. a
        |= b
        |> (|>)
        |> (<<)
        |> (//)
",
        ),
    ];
    let facts = [
        r#"["|.",5,"src/Parser.elm:|.",null,0]"#,
        r#"["|.",6,"src/Parser.elm:|.",null,0]"#,
        r#"["|=",7,"src/Parser.elm:|=",null,0]"#,
    ];
    let absent = [r#"["<|""#, r#"["|>""#, r#"["<<""#, r#"["//""#];
    all("operators", &files, &facts, &absent);
}

#[test]
fn qualified_call_is_not_shadowed_by_submodule_import() {
    let files = [
        (
            "src/Internal/Model.elm",
            "module Internal.Model exposing (Style(..))
type Style = Style String
",
        ),
        (
            "src/Internal/Style.elm",
            "module Internal.Style exposing (classes)
classes x = x
",
        ),
        (
            "src/Font.elm",
            "module Font exposing (make)
import Internal.Model as Internal
import Internal.Style exposing (classes)
make s = Internal.Style (Internal.Style.classes s)
",
        ),
    ];
    let facts = [
        r#"["Internal.Style",4,"src/Internal/Model.elm:Style",null,1]"#,
        r#"["Internal.Style.classes",4,"src/Internal/Style.elm:classes",null,0]"#,
    ];
    all("submodule_shadow", &files, &facts, &[]);
}
