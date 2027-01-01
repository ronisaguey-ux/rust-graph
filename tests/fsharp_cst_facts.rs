//! F# CST fact extraction tests for `application`, `let_binding`, mutable/ref
//! assignments, and expression-valued control flow (`if`, `unary`, `lambda`).

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-fscst-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            let target = dir.join(file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, source).unwrap();
        }
        Tree(dir)
    }

    fn build(&self, extra_args: &[&str]) -> (String, String) {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache"])
            .args(extra_args)
            .env("RG_AUDIT", "1")
            .env("RG_LOSSES", "1")
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn fsharp_application_extracts_parenthesized_and_curried_arguments() {
    let source = "\
module XmlHelpers

let writeXml (serializer: obj) (writer: obj) (item: obj) =
    serializer.Serialize(writer, item)

let calc a b =
    min a b

let run () =
    let total = calc 1 2
    let pair = (total, 3)
    let (left, right) = pair
    let res = if left > 0 then right else total
    let fnVal = fun x -> calc x res
    fnVal ()
";
    let tree = Tree::new("apps", &[("XmlHelpers.fs", source)]);
    let (json, stderr) = tree.build(&["--deep"]);

    // Method call with parenthesized comma arguments must carry both args, not `[]`.
    assert!(
        json.contains(r#""Serialize""#) || json.contains("serializer.Serialize"),
        "missing Serialize call:\n{json}"
    );
    assert!(
        json.contains(r#"["n","writer"],["n","item"]"#),
        "Serialize call lost its arguments:\n{json}"
    );
    // Curried application `min a b` carries both arguments.
    assert!(
        json.contains(r#"["n","a"],["n","b"]"#),
        "curried `min a b` lost its arguments:\n{json}"
    );
    // `let` value binding emits CST assignment event for `total` and tuple `(left, right)`.
    assert!(
        json.contains(r#"["a",10,["total"],["c","#),
        "missing CST let assignment for `total`:\n{json}"
    );
    assert!(
        json.contains(r#"["a",12,["left","right"],["n","pair"]]"#),
        "missing CST tuple let assignment for `(left, right)`:\n{json}"
    );
    // `if/then/else` expression binding preserves branch names.
    assert!(
        json.contains(r#"["a",13,["res"],["m",["#),
        "missing CST `if` expression assignment for `res`:\n{json}"
    );
    // Auto mode must have zero fallbacks and zero loss rows.
    let (_, auto_err) = tree.build(&[]);
    assert!(
        auto_err.contains("0 fallbacks"),
        "unexpected fallback in auto mode:\n{auto_err}\ndeep stderr:\n{stderr}"
    );
    assert!(
        !auto_err.lines().any(|l| l.starts_with("loss\t")),
        "unexpected loss rows in auto mode:\n{auto_err}"
    );
}

#[test]
fn fsharp_mutable_and_ref_assignments_and_new_unary() {
    let source = "\
module StateOps

let update (items: int[]) (counter: int ref) (raw: string) =
    let reader = new StringReader(raw)
    let mutable acc = 0
    acc <- acc + 1
    counter := acc
    reader
";
    let tree = Tree::new("mut", &[("StateOps.fs", source)]);
    let (json, _) = tree.build(&["--deep"]);

    // `new StringReader(raw)` unwraps unary `new` to the `StringReader(raw)` call.
    assert!(
        json.contains(r#"["a",4,["reader"],["c","#) && json.contains(r#"[["n","raw"]]"#),
        "missing CST `new StringReader(raw)` assignment:\n{json}"
    );
    // Mutable `<-` and ref `:=` emit CST `a` events.
    assert!(
        json.contains(r#"["a",6,["acc"],["m",[["n","acc"],0]]]"#),
        "missing CST mutable `<-` assignment:\n{json}"
    );
    assert!(
        json.contains(r#"["a",7,["counter"],["n","acc"]]"#),
        "missing CST ref `:=` assignment:\n{json}"
    );

    let (_, auto_err) = tree.build(&[]);
    assert!(auto_err.contains("0 fallbacks"), "unexpected fallback:\n{auto_err}");
}

#[test]
fn fsharp_comprehensions_amp_and_static_let_extract_clean_facts() {
    let source = "\
module ExtendedCst

type Boxed() =
    static let seed = 42
    static do ignore seed
    member _.Compute(xs: int list, flag: bool) =
        let doubled = [| for x in xs -> x + seed |]
        let ok = flag && doubled.Length > 0
        let ptr = &seed
        if ok then ptr else ptr
";
    let tree = Tree::new("ext", &[("ExtendedCst.fs", source)]);
    let (json, _) = tree.build(&["--deep"]);

    // `static let seed = 42` is extracted as a member/value symbol and assignment.
    assert!(
        json.contains(r#""name":"seed""#) || json.contains(r#"["a",4,["seed"]"#),
        "missing CST fact for `static let seed`:
{json}"
    );
    // `for x in xs -> x + seed` comprehension preserves `xs` and `seed` without error.
    assert!(
        json.contains(r#"["a",7,["doubled"]"#),
        "missing CST assignment for `for ... -> ...` comprehension:
{json}"
    );
    // `&seed` unary amp unwraps to `["n","seed"]`.
    assert!(
        json.contains(r#"["a",9,["ptr"],["n","seed"]]"#),
        "missing CST unwrapped `&seed` unary amp assignment:
{json}"
    );

    let (_, auto_err) = tree.build(&[]);
    assert!(auto_err.contains("0 fallbacks"), "unexpected fallback:
{auto_err}");
    assert!(
        !auto_err.lines().any(|l| l.starts_with("loss\t")),
        "unexpected loss rows:
{auto_err}"
    );
}
