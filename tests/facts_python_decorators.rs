//! A Python decorator is a framework's registration point.
//!
//! `@app.route`, `@pytest.fixture` and a local `@register` all mean "the
//! framework will call this", so the decorated symbol carries the decorator's
//! name. The annotation stays on the decorated object: `@dataclass` on a class
//! says nothing about its methods. `@wraps(fn)` additionally names `fn`, the
//! function it wraps, as a reference.
//!
//! Run with `cargo test --features "deep parser" --test facts_python_decorators`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-pydecorators-{}-{name}", std::process::id()));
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

fn row<'a>(json: &'a str, id: &str) -> &'a str {
    let needle = format!(r#""id":"{id}""#);
    json.lines().find(|line| line.contains(&needle)).unwrap_or_else(|| panic!("no row for {id}\n{json}"))
}

fn annotated(json: &str, id: &str, name: &str) -> bool {
    row(json, id).contains(&format!(r#""annotations":["{name}"]"#))
}

fn has_call(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"call""#))
}

#[test]
fn routing_registry_and_fixture_decorators_stay_on_their_symbols() {
    let source = "\
def original():
    pass

@app.route(\"/x\")
def route_handler():
    pass

@router.get(\"/y\")
def router_handler():
    pass

@click.command
def click_command():
    pass

@celery.task
def celery_task():
    pass

@pytest.fixture
def fixture():
    pass

@app.task
def app_task():
    pass

REGISTRY = {}

def register(fn):
    REGISTRY[fn.__name__] = fn
    return fn

@register
def registered():
    pass

@functools.wraps(original)
def wrapper():
    pass

@dataclass
class Model:
    def method(self):
        pass
";
    let json = Tree::new("decorators", &[("a.py", source)]).json();
    for (id, name) in [
        ("a.py:route_handler", "app.route"),
        ("a.py:router_handler", "router.get"),
        ("a.py:click_command", "click.command"),
        ("a.py:celery_task", "celery.task"),
        ("a.py:fixture", "pytest.fixture"),
        ("a.py:app_task", "app.task"),
        ("a.py:registered", "register"),
        ("a.py:wrapper", "functools.wraps"),
    ] {
        assert!(annotated(&json, id, name), "{}: {}", id, row(&json, id));
    }
    // `@wraps(original)` names the wrapped function.
    assert!(has_call(&json, "a.py:<module>", "a.py:original"), "{json}");
    // `@dataclass` decorates the class, never its methods.
    assert!(annotated(&json, "a.py:Model", "dataclass"), "{}", row(&json, "a.py:Model"));
    assert!(!row(&json, "a.py:Model.method").contains("annotations"), "{}", row(&json, "a.py:Model.method"));
}
