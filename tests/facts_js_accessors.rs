//! Accessor members, `defineProperty` and event-handler registration.
//!
//! A getter/setter declares a member that a read or write names, a literal
//! property name in `Object.defineProperty` names that member, and a handler
//! passed to `addEventListener` / `.on` / `.once` / `.off` is referenced
//! by value. Event-name strings are not symbol references and an inline arrow
//! handler adds nothing beyond itself.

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
        let dir = std::env::temp_dir().join(format!("rust-graph-accessors-{}-{name}-{serial}", std::process::id()));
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

fn has_call(json: &str, caller: &str, callee: &str, line: u32) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}","line":{line}"#);
    json.contains(&edge)
}

#[test]
fn class_accessors_are_members() {
    let json = Tree::new(
        "class",
        &[(
            "a.js",
            "class A {\n  get x() { return 1; }\n  set x(v) {}\n}\nconst o = new A();\no.x;\no.x = 2;\n",
        )],
    )
    .json();
    // Both accessors are declared. A read and a write spell the same member
    // path, so both bind the first row (the getter); the record does not say
    // which accessor a line means.
    assert!(json.matches(r#""callee":"a.js:A.x""#).count() >= 1, "{json}");
    assert!(json.contains("a.js:A.x@3"), "the setter is declared: {json}");
    assert!(has_call(&json, "a.js:<module>", "a.js:A.x", 6), "{json}");
    assert!(has_call(&json, "a.js:<module>", "a.js:A.x@3", 7), "{json}");
}

#[test]
fn object_accessors_are_members() {
    let json = Tree::new(
        "object",
        &[(
            "a.js",
            "const o = {\n  get x() { return 1; },\n  set x(v) {},\n};\no.x;\no.x = 2;\n",
        )],
    )
    .json();
    assert!(has_call(&json, "a.js:<module>", "a.js:x", 5), "{json}");
    assert!(json.contains(r#""caller":"a.js:<module>","callee":"a.js:x@3""#), "the write did not take the setter: {json}");
}

#[test]
fn private_accessors_and_unknown_members() {
    let json = Tree::new(
        "private",
        &[("a.js", "class A {\n  get #x() { return 1; }\n  set #x(v) {}\n  m() { return this.#x; }\n}\n")],
    )
    .json();
    assert!(json.contains(r#""callee":"a.js:A.x""#), "the private accessor is a member: {json}");

    let json = Tree::new("unknown", &[("a.js", "const o = {};\no.notDeclared;\n")]).json();
    assert!(!json.contains(r#""callee":"a.js:notDeclared""#), "an undeclared member bound: {json}");
}

#[test]
fn define_property_with_a_literal_name_names_the_member() {
    let json = Tree::new(
        "define",
        &[(
            "a.js",
            "class A {\n  get x() { return 1; }\n}\nObject.defineProperty(A.prototype, 'x', { value: 2 });\n",
        )],
    )
    .json();
    assert!(has_call(&json, "a.js:<module>", "a.js:A.x", 4), "{json}");
}

#[test]
fn registered_event_handlers_are_referenced() {
    let json = Tree::new(
        "events",
        &[(
            "a.js",
            "function handler() {}\nfunction fn() {}\nel.addEventListener('click', handler);\nemitter.on('event', fn);\nemitter.once('event', fn);\nemitter.off('event', fn);\nprocess.on('SIGINT', handler);\n",
        )],
    )
    .json();
    for (callee, line) in [("handler", 3), ("fn", 4), ("fn", 5), ("fn", 6), ("handler", 7)] {
        assert!(has_call(&json, "a.js:<module>", &format!("a.js:{callee}"), line), "{callee}:{line}: {json}");
    }
    for name in ["click", "event", "SIGINT"] {
        assert!(!json.contains(&format!(r#""callee":"a.js:{name}""#)), "an event string became a symbol: {name}");
    }
}

#[test]
fn an_inline_handler_adds_nothing_extra() {
    let json = Tree::new("inline", &[("a.js", "el.addEventListener('click', () => {});\n")]).json();
    assert!(!json.contains(r#""kind":"call""#), "an inline handler added a call: {json}");
}

#[test]
fn a_write_references_the_setter() {
    let json = Tree::new(
        "setter",
        &[(
            "a.js",
            "class A {\n  get x() { return 1; }\n  set x(v) {}\n}\nconst o = new A();\no.x = 2;\n",
        )],
    )
    .json();
    assert!(json.contains(r#""caller":"a.js:<module>","callee":"a.js:A.x@3""#), "{json}");
}

#[test]
fn a_literal_computed_access_is_the_same_member() {
    let json = Tree::new(
        "computed",
        &[("a.js", "class A {\n  get x() { return 1; }\n}\nconst o = new A();\no[\"x\"];\n")],
    )
    .json();
    assert!(json.contains(r#""callee":"a.js:A.x""#), "{json}");
}

#[test]
fn other_names_private_fields_and_ownerless_getters_stay_out() {
    let json = Tree::new(
        "negative",
        &[(
            "a.js",
            "class A {\n  get prop() { return 1; }\n  #x = 0;\n  m() { return this.#x; }\n}\nconst o = new A();\no.other;\n({ get orphan() { return 1; } });\nunknown.orphan;\n",
        )],
    )
    .json();
    assert!(!json.contains(r#""callee":"a.js:prop""#), "another name referenced prop: {json}");
    let private = json
        .lines()
        .find(|line| line.contains(r#""callee":"a.js:A.x""#))
        .unwrap_or_else(|| panic!("the private member did not bind: {json}"));
    assert!(private.contains(r#""strategy":"same-class""#), "a private field read as an accessor: {private}");
    assert!(!json.contains(r#""caller":"a.js:<module>","callee":"a.js:orphan""#), "an ownerless getter was invented: {json}");
}

#[test]
fn an_unknown_owner_keeps_an_accessor_weakly() {
    let json = Tree::new(
        "weak",
        &[("a.js", "const p = { get prop() { return 1; } };\nunknown.prop;\n")],
    )
    .json();
    let weak = json
        .lines()
        .find(|line| line.contains(r#""callee":"a.js:prop""#))
        .unwrap_or_else(|| panic!("no weak reference: {json}"));
    assert!(weak.contains(r#""kind":"include""#) && weak.contains(r#""strategy":"weak-member""#), "{weak}");
    assert!(!weak.contains(r#""kind":"call""#), "a weak member became a call: {weak}");
}
