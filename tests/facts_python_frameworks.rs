//! Framework-declared Python roots: a class or function the framework
//! invokes through a name, not through a resolved call.
//!
//! Django's models and class-based views, FastAPI's dependencies, SQLAlchemy's
//! relationship targets, and pytest's fixture parameters all name symbols in
//! positions the language treats as data. The graph records those references so
//! the declarations are not read as dead.
//!
//! Run with `cargo test --features "deep parser" --test facts_python_frameworks`.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-pyframeworks-{}-{name}", std::process::id()));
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

fn has_edge(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge))
}

fn has_edge_strategy(json: &str, caller: &str, callee: &str, strategy: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(&format!(r#""strategy":"{strategy}""#)))
}

fn has_symbol(json: &str, id: &str) -> bool {
    json.contains(&format!(r#""id":"{id}""#))
}

#[test]
fn django_models_views_and_urls_are_roots() {
    let source = "\
from django.db import models
from django.views import View

class Post(models.Model):
    title = models.CharField(max_length=10)

class PostView(View):
    def get(self, request):
        pass

    def post(self, request):
        pass

def index(request):
    pass

urlpatterns = [path(\"\", index)]
Post.objects.filter(title=\"x\")
";
    let json = Tree::new("django", &[("a.py", source)]).json();
    // A model field is a member, not a loose class attribute.
    assert!(has_symbol(&json, "a.py:Post.title"), "{json}");
    // The framework invokes the HTTP methods of a class-based view.
    assert!(has_edge_strategy(&json, "a.py:PostView", "a.py:PostView.get", "framework"), "{json}");
    assert!(has_edge_strategy(&json, "a.py:PostView", "a.py:PostView.post", "framework"), "{json}");
    // `Post.objects` is the model's manager.
    assert!(has_edge_strategy(&json, "a.py:<module>", "a.py:Post", "manager"), "{json}");
    // `path("", index)` names the view.
    assert!(has_edge(&json, "a.py:<module>", "a.py:index"), "{json}");
}

#[test]
fn fastapi_dependencies_and_pydantic_fields_are_roots() {
    let source = "\
from fastapi import Depends, FastAPI
from pydantic import BaseModel

app = FastAPI()

class Item(BaseModel):
    name: str = \"x\"

def get_db():
    pass

@app.get(\"/items\")
def items(db = Depends(get_db)):
    pass
";
    let json = Tree::new("fastapi", &[("b.py", source)]).json();
    assert!(has_symbol(&json, "b.py:Item.name"), "{json}");
    assert!(has_edge(&json, "b.py:items", "b.py:get_db"), "{json}");
    assert!(json.contains(r#""annotations":["app.get"]"#), "{json}");
}

#[test]
fn sqlalchemy_targets_and_column_defaults_are_references() {
    let source = "\
from sqlalchemy import Column, DateTime
from sqlalchemy.orm import relationship

class User(Base):
    pass

def now():
    pass

class Post(Base):
    author = relationship(\"User\")
    created = Column(DateTime, default=now)
";
    let json = Tree::new("sqlalchemy", &[("c.py", source)]).json();
    assert!(has_edge(&json, "c.py:<module>", "c.py:User"), "{json}");
    assert!(has_edge(&json, "c.py:<module>", "c.py:now"), "{json}");
}

#[test]
fn pytest_fixture_parameters_are_roots() {
    let source = "\
import pytest

@pytest.fixture
def db_session():
    pass

def test_x(db_session):
    pass
";
    let json = Tree::new("pytest", &[("e.py", source)]).json();
    assert!(has_edge_strategy(&json, "e.py:test_x", "e.py:db_session", "fixture"), "{json}");
}

#[test]
fn ordinary_class_attributes_and_migration_strings_are_not_roots() {
    let source = "\
class Plain:
    value = 1

def Model():
    pass

migration = \"Model\"
";
    let json = Tree::new("negative", &[("d.py", source)]).json();
    // A plain class attribute is still an ordinary member.
    assert!(has_symbol(&json, "d.py:Plain.value"), "{json}");
    // A string in a migration is not a reference to the model.
    assert!(!has_edge(&json, "d.py:<module>", "d.py:Model"), "{json}");
}
