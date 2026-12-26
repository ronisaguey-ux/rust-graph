//! Barrel re-exports reference every symbol they forward.
//!
//! `export * from './a'` references all of a's exports, `export { a, b as c }`
//! references a and b (c is the local alias), and `export * as ns` references
//! the target module. A chain forwards through each barrel, and a name the
//! target does not export stays unreferenced.
//!
//! A `require` is no re-export of its own. It references what it exports only
//! if the module, or a member of it, ends up in the exports of the file.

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
        let dir = std::env::temp_dir().join(format!("rust-graph-barrels-{}-{name}-{serial}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            fs::write(dir.join(file), source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self) -> String {
        self.read_with("--deep")
    }

    fn read_with(&self, reader: &str) -> String {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache", reader])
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
fn a_star_reexport_references_every_export() {
    let json = Tree::new(
        "star",
        &[
            ("a.js", "export function foo() {}\nexport function bar() {}\n"),
            ("b.js", "export * from './a';\n"),
        ],
    )
    .json();
    for name in ["foo", "bar"] {
        assert!(has_edge(&json, "b.js:<module>", &format!("a.js:{name}"), "include"), "{name}: {json}");
    }
}

#[test]
fn a_named_reexport_with_an_alias_references_the_source_names() {
    let json = Tree::new(
        "named",
        &[
            ("a.js", "export function a() {}\nexport function b() {}\n"),
            ("barrel.js", "export { a, b as c } from './a';\n"),
        ],
    )
    .json();
    for name in ["a", "b"] {
        assert!(has_edge(&json, "barrel.js:<module>", &format!("a.js:{name}"), "include"), "{name}: {json}");
    }
    assert!(!has_edge(&json, "barrel.js:<module>", "a.js:c", "include"), "the alias is not a target: {json}");
}

#[test]
fn a_namespace_reexport_references_the_module() {
    let json = Tree::new(
        "namespace",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "export * as ns from './a';\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<module>", "a.js:<module>", "include"), "{json}");
}

#[test]
fn a_chain_forwards_through_each_barrel() {
    let json = Tree::new(
        "chain",
        &[
            ("a.js", "export function foo() {}\n"),
            ("b.js", "export * from './a';\n"),
            ("c.js", "export * from './b';\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "b.js:<module>", "a.js:foo", "include"), "{json}");
    assert!(has_edge(&json, "c.js:<module>", "a.js:foo", "include"), "{json}");
}

#[test]
fn missing_names_and_modules_stay_unreferenced() {
    let json = Tree::new(
        "missing-name",
        &[
            ("a.js", "export function other() {}\n"),
            ("b.js", "export { missing } from './a';\n"),
        ],
    )
    .json();
    assert!(!has_edge(&json, "b.js:<module>", "a.js:other", "include"), "an unrelated name: {json}");
    assert!(!json.contains(r#""callee":"a.js:missing""#), "a missing name: {json}");

    let json = Tree::new(
        "missing-default",
        &[("x.js", "export function foo() {}\n"), ("y.js", "import def from './x';\ndef();\n")],
    )
    .json();
    assert!(!json.contains(r#""callee":"x.js:foo""#), "a default import with no default export: {json}");

    let json = Tree::new("missing-module", &[("z.js", "export * from './nowhere';\n")]).json();
    assert!(!json.contains(r#""caller":"z.js:<module>","callee""#), "an unresolved module: {json}");
}

/// What the barrel edges of `index.js` reference, given its text. Around it
/// are `a.js`, which exports two functions and keeps a third, `b.js`, which
/// exports one, `uses.js`, which exports its own and requires `./a`, and
/// `passes.js`, which exports what `./a` does.
fn referenced(source: &str, reader: &str) -> Vec<String> {
    let json = Tree::new(
        "require",
        &[
            ("a.js", "export function foo() {}\nexport function bar() {}\nfunction kept() {}\n"),
            ("b.js", "export function baz() {}\n"),
            ("uses.js", "const a = require('./a');\nfunction own() { return a.foo(); }\nmodule.exports = { own };\n"),
            ("passes.js", "module.exports = { ...require('./a') };\n"),
            ("index.js", source),
        ],
    )
    .read_with(reader);
    let edge = r#""caller":"index.js:<module>","callee":""#;
    let barrel = json.lines().filter(|line| line.contains(r#""strategy":"barrel""#));
    let mut names: Vec<String> = barrel
        .filter_map(|line| Some(line.split_once(edge)?.1.split('"').next()?.to_string()))
        .filter(|name| !name.ends_with(":<module>"))
        .collect();
    names.sort();
    names
}

#[test]
fn a_require_that_is_only_used_references_nothing() {
    for source in [
        "require('./a');\n",
        "require('./a').foo();\n",
        "const a = require('./a');\na.foo();\n",
        "const { foo } = require('./a');\nfoo();\n",
        "function run() {\n  const a = require('./a');\n  return a.foo();\n}\n",
        "let a;\nfunction run() {\n  a ??= require('./a');\n  return a.foo();\n}\n",
        "app.use(require('./a'));\n",
        // What the file exports is made with the module, but is not the module.
        "const a = require('./a');\nmodule.exports = { own() { return a.foo(); } };\n",
        "const a = require('./a');\nexports.own = function () { return a.foo(); };\n",
        "const a = require('./a');\nexports.kind = a.foo() ? typeof a : 1;\n",
        "const a = require('./a');\nmodule.exports = make(a);\n",
        "const a = require('./a');\nmodule.exports = class extends a.Base {};\n",
        "module.exports = require('./a')(app);\n",
        "exports.load = () => require('./a');\n",
        // A parent, and the key of a property.
        "const Foo = require('./a');\nfunction Own() {}\nObject.setPrototypeOf(Own, Foo);\nmodule.exports = Own;\n",
        "const { foo } = require('./a');\nfunction own() {}\nObject.defineProperty(own, foo, { value: 1 });\nmodule.exports = own;\n",
        "const { foo } = require('./a');\nObject.defineProperty(exports, foo, { value: 1 });\n",
        "const { foo } = require('./a');\nexports.own = assignFunctionName(foo, () => 1);\n",
        // The head of a bundle that runs everywhere.
        "(function (global, factory) {\n  typeof exports === 'object' ? factory(exports, require('./a')) : factory(global.own = {}, global.a);\n})(this, function (exports, a) {\n  exports.own = () => a.foo();\n});\n",
    ] {
        assert_eq!(referenced(source, "--deep"), [""; 0], "{source}");
        assert_eq!(referenced(source, "--lexer"), [""; 0], "with the lexer: {source}");
    }
}

#[test]
fn a_require_that_is_exported_references_every_export() {
    for source in [
        "module.exports = require('./a');\n",
        "exports = module.exports = require('./a');\n",
        "module.exports = own || require('./a');\n",
        "module.exports = own ? own : require('./a');\n",
        "module.exports = { ...require('./a') };\n",
        "module.exports = { get: require('./a') };\n",
        "module.exports = { get a() { return require('./a'); } };\n",
        "module.exports = Object.assign({}, require('./a'));\n",
        "Object.assign(exports, require('./a'));\n",
        "exports.a = require('./a');\n",
        "exports.a = __importStar(require('./a'));\n",
        "export default require('./a');\n",
        // By way of a variable.
        "const a = require('./a');\nmodule.exports = a;\n",
        "const type = require('./a');\nmodule.exports = { type };\n",
        "const a = require('./a');\nexport { a };\n",
        "const { foo, ...rest } = require('./a');\nexports.rest = rest;\n",
        "const api = {};\napi.a = require('./a');\nmodule.exports = api;\n",
        "const api = module.exports = function () {};\napi.a = require('./a');\n",
        "let a;\nmodule.exports = {\n  get a() {\n    a ??= require('./a');\n    return a;\n  },\n};\n",
        // What compilers write for `export * from './a'`.
        "__exportStar(require('./a'), exports);\n",
        "tslib_1.__exportStar(require('./a'), exports);\n",
        "__export(require('./a'));\n",
        "__reExport(index_exports, require('./a'), module.exports);\n",
        "var _a = require('./a');\nObject.keys(_a).forEach(function (key) {\n  Object.defineProperty(exports, key, { get: function () { return _a[key]; } });\n});\n",
    ] {
        assert_eq!(referenced(source, "--deep"), ["a.js:bar", "a.js:foo"], "{source}");
    }
}

#[test]
fn a_member_of_a_require_that_is_exported_references_that_name() {
    for source in [
        "module.exports = require('./a').foo;\n",
        "exports.own = require('./a')['foo'];\n",
        "const foo = require('./a').foo;\nexports.foo = foo;\n",
        "const { foo } = require('./a');\nmodule.exports = { foo };\n",
        "const { foo: own = 1 } = require('./a');\nexports.own = own;\n",
        "const a = require('./a');\na.bar();\nexports.foo = a.foo;\n",
        "exports.foo = require('./passes').foo;\n",
        // What compilers write for `export { foo } from './a'`.
        "var a_1 = require('./a');\nObject.defineProperty(exports, 'foo', { enumerable: true, get: function () { return a_1.foo; } });\n",
        "_export(exports, {\n  foo: function () {\n    return _a.foo;\n  }\n});\nconst _a = require('./a');\n",
        "__export(index_exports, { foo: () => import_a.foo });\nmodule.exports = __toCommonJS(index_exports);\nvar import_a = require('./a');\n",
    ] {
        assert_eq!(referenced(source, "--deep"), ["a.js:foo"], "{source}");
    }
}

#[test]
fn a_name_that_is_passed_on_comes_from_the_first_module_that_has_it() {
    let json = Tree::new(
        "first",
        &[
            ("box.js", "class Box {\n  foo() {}\n}\nexports.Box = Box;\n"),
            ("a.js", "function foo() {}\nexports.foo = foo;\n"),
            // This one keeps its `foo` to itself.
            ("late.js", "function foo() {}\nexports.late = () => foo();\n"),
            (
                "all.js",
                "__exportStar(require('./box'), exports);\n__exportStar(require('./a'), exports);\n__exportStar(require('./late'), exports);\n",
            ),
            ("index.js", "exports.foo = require('./all').foo;\n"),
        ],
    )
    .json();
    assert!(has_edge(&json, "index.js:<module>", "a.js:foo", "include"), "{json}");
    for wrong in ["box.js:Box.foo", "late.js:foo"] {
        assert!(!has_edge(&json, "index.js:<module>", wrong, "include"), "{wrong}: {json}");
    }
}

#[test]
fn a_used_require_does_not_widen_a_barrel() {
    let star = "export * from './b';\nconst a = require('./a');\na.foo();\n";
    for reader in ["--deep", "--lexer"] {
        assert_eq!(referenced(star, reader), ["b.js:baz"], "{reader}");
    }
    let chain = "module.exports = require('./uses');\n";
    assert_eq!(referenced(chain, "--deep"), ["uses.js:own"], "what ./uses requires is not passed on");
}

#[test]
fn the_lexer_reads_a_helper_that_fills_the_exports() {
    for source in [
        "__exportStar(require('./a'), exports);\n",
        "__export(require('./a'));\n",
        "Object.assign(module.exports, require('./a'));\n",
    ] {
        assert_eq!(referenced(source, "--lexer"), ["a.js:bar", "a.js:foo"], "{source}");
    }
}
