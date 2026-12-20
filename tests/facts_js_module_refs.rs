//! Import, re-export and default-export edges across JavaScript modules.
//!
//! `export { foo } from './a'` and `export * from './a'` re-export a name, so
//! a consumer that imports it reaches `a`'s declaration. A default import
//! (`import def from './x'`) names the target's default export even though the
//! import table has no name for it, and `export { default as Bar }` forwards
//! it. Namespace and aliased imports already resolved and are pinned here; a
//! re-export of a name the source module does not declare stays unresolved.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("rust-graph-modules-{}-{name}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self) -> String {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache", "--deep"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn has_edge(json: &str, caller: &str, callee: &str, kind: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(&format!(r#""kind":"{kind}""#)))
}

#[test]
fn a_named_and_a_star_reexport_reach_the_source_declaration() {
    for (name, reexport) in [("named", "export { foo } from './a';\n"), ("star", "export * from './a';\n")] {
        let json = Tree::new(
            name,
            &[
                ("a.js", "export function foo() {}\n"),
                ("b.js", reexport),
                ("c.js", "import { foo } from './b';\nfoo();\n"),
            ],
        )
        .json();
        assert!(has_edge(&json, "c.js:<module>", "a.js:foo", "call"), "{name}: {json}");
    }
}

#[test]
fn a_default_import_and_a_default_reexport_reach_the_default_export() {
    let json = Tree::new(
        "default-import",
        &[
            ("x.js", "export default function def() {}\n"),
            ("y.js", "import def from './x';\ndef();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "y.js:<module>", "x.js:def", "call"), "{json}");

    let json = Tree::new(
        "default-reexport",
        &[
            ("b.js", "export default function Bar() {}\n"),
            ("c.js", "export { default as Bar } from './b';\n"),
            ("d.js", "import { Bar } from './c';\nBar();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "d.js:<module>", "b.js:Bar", "call"), "{json}");
}

#[test]
fn namespace_and_aliased_imports_resolve_their_member() {
    let json = Tree::new(
        "namespace",
        &[
            ("x.js", "export function foo() {}\n"),
            ("y.js", "import * as ns from './x';\nns.foo();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "y.js:<module>", "x.js:foo", "call"), "{json}");

    let json = Tree::new(
        "aliased",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "import { foo as bar } from './a';\nbar();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<module>", "a.js:foo", "call"), "{json}");
}

#[test]
fn a_reexport_of_an_undeclared_name_stays_unresolved() {
    let json = Tree::new(
        "missing",
        &[
            ("a.js", "export function other() {}\n"),
            ("b.js", "function missing() {}\nexport { missing } from './a';\n"),
            ("c.js", "import { missing } from './b';\nmissing();\n"),
        ],
    )
    .json();
    assert!(!has_edge(&json, "c.js:<module>", "b.js:missing", "call"), "bound the local twin: {json}");
    assert!(!has_edge(&json, "c.js:<module>", "a.js:other", "call"), "bound an unrelated name: {json}");
}
