//! F# member and value declarations produce owned symbols.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-fsmember-{}-{name}", std::process::id()));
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
fn fsharp_members_and_values_become_owned_symbols() {
    let source = "\
module Members

type ISerializer =
    abstract member Serialize: obj -> byte array
    abstract member Deserialize<'T> : string -> 'T

type Foo(seed: int) =
    member val Auto = seed
    member _.Value = seed
    member this.Add y = seed + y
    member __.Run () = this.Add 1
    static member Default = Foo(0)
    val mutable Field: int

let make () = Foo(1)
";
    let tree = Tree::new("symbols", &[("Members.fs", source)]);
    let (json, _) = tree.build(&["--deep"]);

    for (owner, name) in [
        ("ISerializer", "Serialize"),
        ("ISerializer", "Deserialize"),
        ("Foo", "Auto"),
        ("Foo", "Value"),
        ("Foo", "Add"),
        ("Foo", "Run"),
        ("Foo", "Default"),
        ("Foo", "Field"),
    ] {
        let id = format!(r#""id":"Members.fs:{owner}.{name}""#);
        assert!(json.contains(&id), "missing {owner}.{name} symbol:\n{json}");
    }
    assert!(!json.contains(r#""name":"this""#), "receiver became a symbol:\n{json}");
    assert!(!json.contains(r#""name":"_""#), "wildcard receiver became a symbol:\n{json}");
    assert!(!json.contains(r#""name":"__""#), "double-underscore receiver became a symbol:\n{json}");

    let (_, auto_err) = tree.build(&[]);
    assert!(auto_err.contains("0 fallbacks"), "unexpected fallback in auto mode:\n{auto_err}");
    assert!(
        !auto_err.lines().any(|line| line.starts_with("loss\t")),
        "unexpected loss rows in auto mode:\n{auto_err}"
    );
}
