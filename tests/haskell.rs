//! Haskell facts: what an expression writes, from the lexer and, in a build
//! that has it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows one reader writes for `files`.
fn build(files: &[(&str, &str)], reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-hs-{}-{}{reader}", std::process::id(), files[0].0.replace('/', "-")));
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a file stands in a directory")).expect("a temporary directory");
        std::fs::write(path, body).expect("the sample is written");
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

fn readers() -> &'static [&'static str] {
    if cfg!(all(feature = "deep", feature = "parser")) { &["--lexer", "--deep"] } else { &["--lexer"] }
}

/// The record of `files`, which is the same from every reader.
#[track_caller]
fn record(files: &[(&str, &str)]) -> String {
    let mut records: Vec<String> = readers().iter().map(|reader| build(files, reader)).collect();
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
fn a_type_names_its_constructors_and_a_class_its_methods() {
    let body = r##"module Shapes (Shape(..), HasArea(area), Tree) where
data Shape = Circle { radius :: Double } | Square Double | Shape :+: Shape
  deriving stock (Eq, Show)
data Tree a where
  Leaf :: Int -> Tree Int
type Shapes = Tree Shape
class (Eq a, Show a) => HasArea a where
  area, side :: a -> Double
  side x = root (area x)
instance HasArea Shape where
  area (Circle r) = pi * r ^ 2
  area (Square s)
    | s > 0, valid s = s * s
    | otherwise = 0
"##;
    holds(
        &record(&[("Shapes.hs", body)]),
        &[
            r#"Shapes.hs:Shape","name":"Shape","owner":"","file":"Shapes.hs","line":2,"end_line":3,"kind":"class""#,
            r#"Shapes.hs:Circle","name":"Circle""#,
            r#""params":["radius"],"visibility":"public""#,
            r#""name":":+:","owner":"""#,
            r#"Shapes.hs:Leaf","name":"Leaf","owner":"","file":"Shapes.hs","line":5,"end_line":5,"kind":"function","lang":"HS","params":[]}"#,
            r#""name":"HasArea","owner":"","file":"Shapes.hs","line":7,"end_line":9,"kind":"class","lang":"HS","params":[],"bases":["Eq","Show"]"#,
            r#"Shapes.hs:area","name":"area","owner":"""#,
            r#"Shapes.hs:Shape.area","name":"area","owner":"Shape""#,
            r#"Shapes.hs:side","events":[["r",9,["c",0,0,[["c",1,0,[["n","x"]]]]]]]"#,
            r#"["b"],["a",11,["r"],0,0],["r",11,["m",[["c",0,0,[]],["n","r"]]]],["e"],["a",12,["s"],0,0],["x",13,["n","s"]],["x",13,["c",1,0,[["n","s"]]]],["b"],["e"],["f"],["j"],["r",14,["n","s"]],["j"]"#,
        ],
    );
}

#[test]
fn a_block_ends_where_its_column_does() {
    let body = r##"module Main where
main = do
  line <- readLine
  let n = parse line
      m = look n
  forM_ [1..n] $ \i -> do
    print i
  case m of
    Just v | big v -> put v
    Nothing -> skip
  if n then a else do b
 where
  look = find table
  put x = write (x + 1)
"##;
    holds(
        &record(&[("Main.hs", body)]),
        &[
            r#"["a",13,["look"],["c",0,0,[["c",1,0,[]]]],0],["a",3,["line"],["c",2,0,[]],0],["a",4,["n"],["c",3,0,[["n","line"]]],0]"#,
            r#"["a",5,["m"],["c",4,0,[["n","n"]]],0],["a",6,["i"],0,0],["x",6,["c",5,0,[["n","n"],["c",6,0,[["n","i"]]]]]]"#,
            r#"["b"],["a",9,["v"],["n","m"],0],["x",9,["c",7,0,[["n","v"]]]],["b"],["j"],["e"],["j"]"#,
            r#"Main.hs:put","events":[["r",14,["c",0,0,[["n","x"]]]]]"#,
        ],
    );
}

#[test]
fn operators_hand_on_what_stands_beside_them() {
    let body = r##"f x = send . pack $ clean x
g x = fetch x >>= store >> done
h x = Pair <$> left x <*> right
i x y = x `mix` y
j c x = c { port = next x, host }
k xs = [use x y | x <- xs, let y = twice x, y > 1]
l = \case { Just y -> run y; _ -> other }
m (view -> Just x) = map (subtract 1) x
n all@T{size = s} = put all s
"##;
    holds(
        &record(&[("a.hs", body)]),
        &[
            r#"["r",1,["c",0,0,[["c",1,0,[["c",2,0,[["n","x"]]]]]]]]"#,
            r#"["r",2,["m",[["c",0,0,[["c",1,0,[["n","x"]]]]],["c",2,0,[]]]]]"#,
            r#"["r",3,["c",0,0,[["c",1,0,[["n","x"]]],["c",2,0,[]]]]]"#,
            r#"["r",4,["c",0,0,[["n","x"],["n","y"]]]]"#,
            r#"["r",5,["m",[["n","c"],["c",0,0,[["n","x"]]],["n","host"]]]]"#,
            r#"["a",6,["x"],["n","xs"],0],["a",6,["y"],["c",0,0,[["n","x"]]],0],["x",6,["n","y"]],["r",6,["c",1,0,[["n","x"],["n","y"]]]]"#,
            r#"["b"],["a",7,["y"],0,0],["e"],["j"],["r",7,["m",[["c",0,0,[["n","y"]]],["c",1,0,[]]]]]"#,
            r#"["a",9,["s"],["n","all"],0],["r",9,["c",0,0,[["n","all"],["n","s"]]]]"#,
            r#"["x",8,["c",0,0,[]]],["a",8,["x"],0,0],["r",8,["c",1,0,[["c",2,0,[0]],["n","x"]]]]"#,
        ],
    );
}

#[test]
fn modules_hand_on_what_they_export() {
    let files = [
        (
            "src/App/Main.hs",
            "module App.Main (main) where\nimport App.Facade\nimport qualified App.Db as Db\nimport qualified App.Sql as Db\n\nmain = do\n  query 1\n  Db.open 2\n  Db.select 3\n  hidden 4\n  Row 5\n",
        ),
        ("src/App/Facade.hs", "module App.Facade (module App.Db) where\nimport App.Db\nimport App.Sql\n"),
        ("src/App/Db.hs", "module App.Db (query, open, Row(..)) where\ndata Row = Row Int | None\nquery x = x\nopen x = x\nhidden x = x\n"),
        ("src/App/Sql.hs", "module App.Sql where\nselect x = x\nhidden x = x\n"),
    ];
    let record = record(&files);
    holds(
        &record,
        &[
            r#""callee":"src/App/Db.hs:query","line":7,"#,
            r#""callee":"src/App/Db.hs:open","line":8,"#,
            r#""callee":"src/App/Sql.hs:select","line":9,"#,
            r#""callee":"src/App/Db.hs:Row","line":11,"#,
        ],
    );
    assert!(!record.contains(":hidden\",\"line\":10"), "a name that is not handed on is bound:\n{record}");
}

#[test]
fn hiding_a_name_leaves_it_to_another_import() {
    let files = [
        ("src/A.hs", "module A where\nfoo x = x\nbar x = x\n"),
        ("src/B.hs", "module B where\nfoo x = x\n"),
        (
            "src/Main.hs",
            "module Main where\nimport A hiding (foo)\nimport B\nimport qualified A as Q hiding (bar)\nmain = do\n  foo 1\n  bar 2\n  A.bar 3\n  Q.foo 4\n  Q.bar 5\n",
        ),
    ];
    let record = record(&files);
    holds(
        &record,
        &[
            r#""caller":"src/Main.hs:main","callee":"src/B.hs:foo","line":6,"#,
            r#""caller":"src/Main.hs:main","callee":"src/A.hs:bar","line":7,"#,
            r#""caller":"src/Main.hs:main","callee":"src/A.hs:bar","line":8,"#,
            r#""caller":"src/Main.hs:main","callee":"src/A.hs:foo","line":9,"#,
        ],
    );
    assert!(!record.contains(r#""callee":"src/A.hs:foo","line":6"#), "hidden foo resolves through A:\n{record}");
    assert!(!record.contains(r#""callee":"src/A.hs:bar","line":10"#), "qualified hidden bar resolves through Q:\n{record}");
    assert!(!record.contains(r#""module":"A","name":"foo","alias":"A""#), "a hiding list is not an import row:\n{record}");
}

#[test]
fn hiding_only_removes_a_name_from_its_own_import() {
    let files = [
        ("src/Main2.hs", "module Main where\nimport A hiding (foo)\nimport A\nmain = foo 1\n"),
        ("src/A.hs", "module A where\nfoo x = x\n"),
    ];
    let record = record(&files);
    holds(&record, &[r#""caller":"src/Main2.hs:main","callee":"src/A.hs:foo","line":4,"#]);
}

#[test]
fn cpp_split_module_header_after_import_has_no_fallback() {
    let iconv_like = r##"{-# LANGUAGE CPP #-}
module GHC.IO.Encoding.Iconv
#if !defined(mingw32_HOST_OS)
    (iconvEncoding,
     mkIconvEncoding
     ) where

import GHC.Internal.IO.Encoding.Iconv

#else
    ( ) where

#endif
"##;
    let explicit_list = r##"{-# LANGUAGE CPP #-}
module Demo.Split
#if !defined(WIN32)
    (run) where

import Data.List (intersperse)

#else
    ( ) where

#endif
run = intersperse
"##;
    holds(
        &record(&[("Iconv.hs", iconv_like), ("Split.hs", explicit_list)]),
        &[
            r#""module":"GHC.Internal.IO.Encoding.Iconv""#,
            r#""module":"Data.List","name":"intersperse""#,
            r#"Split.hs:run""#,
        ],
    );

    let dir = std::env::temp_dir().join(format!("rg-hs-cpp-auto-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("Iconv.hs"), iconv_like).expect("Iconv.hs is written");
    std::fs::write(dir.join("Split.hs"), explicit_list).expect("Split.hs is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .env("RG_AUDIT", "1")
        .env("RG_LOSSES", "1")
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "auto ends with {}", out.status);
    let stderr = String::from_utf8(out.stderr).expect("UTF-8 stderr");
    assert!(stderr.contains("2 deep, 0 lexer, 0 fallbacks"), "expected 0 fallbacks, got:
{stderr}");
}

#[test]
fn record_fields_are_recorded_as_selectors_and_resolved_across_modules() {
    let model = r##"module Rec.Model (Config(..), Entry(..), Port(..), Point(px), Secret) where
data Config = Config
  { cfgHost :: String
  , cfgPort :: Int
  }
data Entry
  = File { entryPath :: String, fileSize :: Int }
  | Dir { entryPath :: String, dirCount :: Int }
newtype Port = Port { unPort :: Int }
data Point = Point { px, py :: Double }
data Secret = Secret { secretKey :: String }
localSum pt = px pt + py pt
"##;
    let main = r##"module Rec.Main where
import Rec.Model
useModel c e p pt s = (cfgHost c, entryPath e, unPort p, px pt, py pt, secretKey s)
"##;
    let rec = record(&[("src/Rec/Main.hs", main), ("src/Rec/Model.hs", model)]);
    holds(
        &rec,
        &[
            r#"src/Rec/Model.hs:cfgHost","name":"cfgHost","owner":"","file":"src/Rec/Model.hs","line":2,"end_line":2,"kind":"function","lang":"HS","params":["_"],"visibility":"public""#,
            r#"src/Rec/Model.hs:cfgPort","name":"cfgPort","owner":"","file":"src/Rec/Model.hs","line":2,"end_line":2,"kind":"function","lang":"HS","params":["_"],"visibility":"public""#,
            r#"src/Rec/Model.hs:entryPath","name":"entryPath","owner":"","file":"src/Rec/Model.hs","line":7,"end_line":7,"kind":"function","lang":"HS","params":["_"],"visibility":"public""#,
            r#"src/Rec/Model.hs:fileSize","name":"fileSize""#,
            r#"src/Rec/Model.hs:dirCount","name":"dirCount""#,
            r#"src/Rec/Model.hs:unPort","name":"unPort","owner":"","file":"src/Rec/Model.hs","line":9,"end_line":9,"kind":"function","lang":"HS","params":["_"],"visibility":"public""#,
            r#"src/Rec/Model.hs:px","name":"px","owner":"","file":"src/Rec/Model.hs","line":10,"end_line":10,"kind":"function","lang":"HS","params":["_"],"visibility":"public""#,
            r#"src/Rec/Model.hs:py","name":"py","owner":"","file":"src/Rec/Model.hs","line":10,"end_line":10,"kind":"function","lang":"HS","params":["_"]}"#,
            r#"src/Rec/Model.hs:secretKey","name":"secretKey","owner":"","file":"src/Rec/Model.hs","line":11,"end_line":11,"kind":"function","lang":"HS","params":["_"]}"#,
            r#""caller":"src/Rec/Model.hs:localSum","callee":"src/Rec/Model.hs:px","line":12,"#,
            r#""caller":"src/Rec/Model.hs:localSum","callee":"src/Rec/Model.hs:py","line":12,"#,
            r#""caller":"src/Rec/Main.hs:useModel","callee":"src/Rec/Model.hs:cfgHost","line":3,"#,
            r#""caller":"src/Rec/Main.hs:useModel","callee":"src/Rec/Model.hs:entryPath","line":3,"#,
            r#""caller":"src/Rec/Main.hs:useModel","callee":"src/Rec/Model.hs:unPort","line":3,"#,
            r#""caller":"src/Rec/Main.hs:useModel","callee":"src/Rec/Model.hs:px","line":3,"#,
        ],
    );
    assert_eq!(
        rec.matches(r#"src/Rec/Model.hs:entryPath","name":"entryPath""#).count(),
        1,
        "shared record field across constructors should be emitted once:\n{rec}"
    );
    assert!(
        !rec.contains(r#""caller":"src/Rec/Main.hs:useModel","callee":"src/Rec/Model.hs:py""#),
        "unexported field py should not resolve across modules:\n{rec}"
    );
    assert!(
        !rec.contains(r#""caller":"src/Rec/Main.hs:useModel","callee":"src/Rec/Model.hs:secretKey""#),
        "abstract type field secretKey should not resolve across modules:\n{rec}"
    );
}
