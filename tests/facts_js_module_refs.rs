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
            let path = dir.join(file);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, source).unwrap();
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

#[test]
fn a_dynamic_import_inside_a_function_names_its_module() {
    let json = Tree::new(
        "dynamic-in-function",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "function load() {\n  return import('./a');\n}\nload();\n"),
        ],
    )
    .json();
    assert!(json.contains(r#""module":"./a","name":"","alias":""#), "the dynamic import is not recorded: {json}");
    assert!(json.contains(r#""target":"a.js""#), "the dynamic import did not resolve: {json}");
}

#[test]
fn a_star_chain_and_an_alias_chain_resolve() {
    let json = Tree::new(
        "star-chain",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "export * from './a';\n"),
            ("c.js", "export * from './b';\n"),
            ("d.js", "import { foo } from './c';\nfoo();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "d.js:<module>", "a.js:foo", "call"), "{json}");

    let json = Tree::new(
        "alias-chain",
        &[
            ("a.js", "export function a() {}\n"),
            ("b.js", "import { a as b } from './a';\nexport { b as c };\n"),
            ("c.js", "import { c } from './b';\nc();\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "c.js:<module>", "a.js:a", "call"), "{json}");
}

#[test]
fn commonjs_export_tables_reference_their_values() {
    let json = Tree::new(
        "commonjs-object",
        &[("a.js", "function a() {}\nfunction b() {}\nmodule.exports = { a, b };\n")],
    )
    .json();
    for name in ["a", "b"] {
        assert!(has_edge(&json, "a.js:<module>", &format!("a.js:{name}"), "include"), "{name}: {json}");
    }

    let json = Tree::new(
        "commonjs-value",
        &[("a.js", "function foo() {}\nmodule.exports = foo;\n")],
    )
    .json();
    assert!(has_edge(&json, "a.js:<module>", "a.js:foo", "include"), "{json}");

    let json = Tree::new(
        "commonjs-member",
        &[("a.js", "function a() {}\nexports.a = a;\n")],
    )
    .json();
    assert!(has_edge(&json, "a.js:<module>", "a.js:a", "call"), "{json}");
}

#[test]
fn unresolved_dynamic_and_string_reexports_invent_nothing() {
    let json = Tree::new(
        "dynamic-missing",
        &[("b.js", "function load() { return import('./missing'); }\n")],
    )
    .json();
    assert!(!json.contains(r#""target":"missing.js""#), "a missing module resolved: {json}");

    let json = Tree::new(
        "string-reexport",
        &[("b.js", "const text = \"export * from './a'\";\n")],
    )
    .json();
    assert!(!json.contains(r#""module":"./a""#), "a string became a re-export: {json}");
}

#[test]
fn node_protocol_and_ancestor_lib_root_imports_resolve_calls() {
    let json = Tree::new(
        "node-protocol-and-lib-root",
        &[
            ("pkg/lib/buffer.js", "function fromBytes(x) { return x; }
module.exports = { fromBytes };
"),
            ("pkg/lib/internal/buffer.js", "function fromBytes(x) { return x; }
module.exports = { fromBytes };
"),
            ("pkg/lib/url.js", "export function fileURLToPath(u) { return u; }
"),
            ("pkg/lib/internal/boot.js", "const { fromBytes } = require('buffer');
fromBytes(1);
"),
            ("pkg/config.mjs", "import { fileURLToPath } from 'node:url';
fileURLToPath('file:///a');
"),
        ],
    )
    .json();
    assert!(
        has_edge(&json, "pkg/lib/internal/boot.js:<module>", "pkg/lib/buffer.js:fromBytes", "call"),
        "expected bare `buffer` require to resolve to ancestor lib/buffer.js: {json}"
    );
    assert!(
        has_edge(&json, "pkg/config.mjs:<module>", "pkg/lib/url.js:fileURLToPath", "call"),
        "expected `node:url` import to resolve to pkg/lib/url.js: {json}"
    );
}

#[test]
fn ts_esm_js_specifiers_and_scoped_workspace_packages_resolve_calls() {
    let json = Tree::new(
        "ts-esm-and-workspace-packages",
        &[
            ("packages/common/utils/shared.utils.ts", "export function isUndefined(v: unknown): boolean { return v === undefined; }
"),
            ("packages/common/index.ts", "export { isUndefined } from './utils/shared.utils.js';
"),
            ("packages/core/service.ts", "import { isUndefined } from '@acme/common';
import { isUndefined as checkUndef } from '../common/utils/shared.utils.js';
export function run(x: unknown) {
    return isUndefined(x) && checkUndef(x);
}
"),
        ],
    )
    .json();
    assert!(
        has_edge(&json, "packages/core/service.ts:run", "packages/common/utils/shared.utils.ts:isUndefined", "call"),
        "expected TS ESM .js specifier and scoped workspace barrel import to resolve call: {json}"
    );
}
