//! Per-language isolation gate: one language's longtail fixtures, one report.
//!
//! A regression in a shared pass shows up as a failure in whichever language
//! test happened to run it, so this gate walks each language of the table and
//! each reader in `src/deep_facts/` against only that language's fixtures and
//! names the language in every failure message. A reader with no longtail
//! fixture directory has nothing to isolate and is skipped; a fixture directory
//! with no `Lang` row fails here, so adding one is a line in this table rather
//! than a silently skipped language. Ruby has a row and no file of its own:
//! `crystal.rs` reads both.

#![cfg(all(feature = "deep", feature = "parser"))]

#[path = "../src/facts.rs"]
mod facts;
#[path = "../src/json.rs"]
mod json;
#[path = "../src/langs.rs"]
mod langs;
#[path = "../src/lexer.rs"]
mod lexer;
#[path = "../src/expr.rs"]
mod expr;
#[path = "../src/parser.rs"]
mod parser;
#[path = "../src/index.rs"]
mod index;
#[path = "../src/resolve.rs"]
mod resolve;
#[path = "../src/sha256.rs"]
mod sha256;
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;
#[path = "../src/pipeline.rs"]
mod pipeline;

// The crate root's `deep_integration` comes from the pipeline's gate glob,
// as in tests/guard_truth.rs, so `deep_facts` and this test share one `Lang`.
use pipeline::gate::*;

use std::fs;
use std::path::{Path, PathBuf};

use deep_integration::Lang;

/// `(reader file stem, language)`. Every `src/deep_facts/<stem>.rs` that has a
/// `crates/deep-grammars/fixtures/longtail/<stem>/` directory must appear here;
/// `go.rs` is the generic walker, not a language, and `c_family.rs` covers
/// several languages with no directory of its own, so neither has a row.
const LANGS: &[(&str, Lang)] = &[
    ("awk", Lang::Awk),
    ("clojure", Lang::Clojure),
    ("elixir", Lang::Elixir),
    ("erlang", Lang::Erlang),
    ("julia", Lang::Julia),
    ("lua", Lang::Lua),
    ("perl", Lang::Perl),
    ("r", Lang::R),
    ("ruby", Lang::Ruby),
    ("shell", Lang::Shell),
    ("solidity", Lang::Solidity),
    ("sql", Lang::Sql),
    ("tcl", Lang::Tcl),
    ("zig", Lang::Zig),
];

fn fixtures(folder: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("crates/deep-grammars/fixtures/longtail")
        .join(folder)
}

#[test]
fn each_language_reads_its_own_longtail_fixtures() {
    let readers = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/deep_facts");
    let mut names: Vec<String> = fs::read_dir(&readers)
        .expect("src/deep_facts")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            (path.extension()? == "rs" && stem != "mod").then_some(stem)
        })
        .collect();
    names.extend(LANGS.iter().map(|(stem, _)| stem.to_string()));
    names.sort();
    names.dedup();

    let mut checked = 0usize;
    for name in &names {
        let dir = fixtures(name);
        if !dir.is_dir() {
            continue;
        }
        let (_, lang) = LANGS
            .iter()
            .find(|(stem, _)| stem == name)
            .unwrap_or_else(|| panic!("language {name}: has longtail fixtures but no Lang row in this gate"));
        let mut files: Vec<PathBuf> = fs::read_dir(&dir)
            .unwrap_or_else(|error| panic!("language {name}: {dir:?}: {error}"))
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        files.sort();
        assert!(!files.is_empty(), "language {name}: no fixtures under {dir:?}");
        for path in files {
            let src = fs::read(&path).unwrap_or_else(|error| panic!("language {name}: {path:?}: {error}"));
            let file = path.file_name().unwrap_or_default().to_string_lossy();
            let cst = deep_integration::parse_file(&src, *lang)
                .unwrap_or_else(|| panic!("language {name}: {file}: the deep parse did not finish"));
            assert_eq!(cst.errors, 0, "language {name}: {file}: {} error nodes in a valid fixture", cst.errors);
            let record = deep_facts::extract(&src, &cst, *lang);
            assert!(
                !record.symbols.is_empty(),
                "language {name}: {file}: the reader wrote no symbol at all"
            );
        }
        checked += 1;
    }
    assert!(checked >= LANGS.len(), "only {checked} languages checked, the table lists {}", LANGS.len());
}

/// No reader file reaches into a sibling reader's module.
///
/// `mod.rs` declares every reader and `use super::*` already brings the shared
/// items in, so two forms are a hidden cross-language dependency: a `use` that
/// names a sibling module, and a `self.method()` whose method exactly one other
/// reader defines. Either one means a change to that language can break this
/// one without its own fixtures moving. `mod.rs` is the hub and `go.rs` is the
/// generic walker every reader dispatches through, so their items are shared,
/// not another language's.
#[test]
fn language_readers_do_not_reach_into_each_other() {
    fn ident_at(text: &str, at: usize) -> &str {
        let bytes = text.as_bytes();
        let mut end = at;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
            end += 1;
        }
        &text[at..end]
    }

    let readers = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/deep_facts");
    let mut sources: Vec<(String, String)> = fs::read_dir(&readers)
        .expect("src/deep_facts")
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            let stem = path.file_stem()?.to_str()?.to_string();
            (path.extension()? == "rs").then(|| {
                let text = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
                (stem, text)
            })
        })
        .collect();
    sources.sort();

    // `c_family` holds what C, C++ and Objective-C read the same way, `c_items`
    // what C and C++ do.
    const SHARED: &[&str] = &["mod", "go", "c_family", "c_items"];
    let is_shared = |name: &str| SHARED.contains(&name);

    // Every `fn name` and the readers that define it: the private item set a
    // sibling could reach into.
    let mut defined: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
    for (name, text) in &sources {
        let mut at = 0usize;
        while let Some(found) = text[at..].find("fn ") {
            let pos = at + found;
            let before_ok = pos == 0
                || (!text.as_bytes()[pos - 1].is_ascii_alphanumeric() && text.as_bytes()[pos - 1] != b'_');
            let ident = ident_at(text, pos + 3);
            if before_ok && !ident.is_empty() {
                let owners = defined.entry(ident).or_default();
                if !owners.contains(&name.as_str()) {
                    owners.push(name.as_str());
                }
            }
            at = pos + 3;
        }
    }

    let mut violations: Vec<String> = Vec::new();
    for (name, text) in &sources {
        // The hub and the walker dispatch into every reader by design; the
        // dependency this gate forbids is one language reaching into another.
        if is_shared(name) {
            continue;
        }
        for (line, raw) in text.lines().enumerate() {
            let trimmed = raw.trim_start();
            // `parser::fortran` is the token reader, not the sibling here.
            if !trimmed.starts_with("use ") || trimmed.starts_with("use crate::parser::") {
                continue;
            }
            for (other, _) in &sources {
                if other == name || is_shared(other) {
                    continue;
                }
                let needle = format!("{other}::");
                if let Some(found) = trimmed.find(&needle) {
                    let boundary = found == 0
                        || (!trimmed.as_bytes()[found - 1].is_ascii_alphanumeric()
                            && trimmed.as_bytes()[found - 1] != b'_');
                    if boundary {
                        violations.push(format!("{name}.rs:{}: use names sibling {other}", line + 1));
                    }
                }
            }
        }
        let mut at = 0usize;
        while let Some(found) = text[at..].find("self.") {
            let pos = at + found + 5;
            let ident = ident_at(text, pos);
            at = pos;
            if ident.is_empty() {
                continue;
            }
            let mut after = pos + ident.len();
            while after < text.len() && matches!(text.as_bytes()[after], b' ' | b'\t') {
                after += 1;
            }
            if text.as_bytes().get(after) != Some(&b'(') {
                continue;
            }
            if let Some(owners) = defined.get(ident) {
                let local = owners.iter().any(|owner| *owner == name.as_str() || is_shared(owner));
                let elsewhere: Vec<&str> = owners
                    .iter()
                    .copied()
                    .filter(|owner| *owner != name.as_str() && !is_shared(owner))
                    .collect();
                if !local && elsewhere.len() == 1 {
                    violations.push(format!("{name}.rs: self.{ident}() is private to {}", elsewhere[0]));
                }
            }
        }
    }

    violations.sort();
    violations.dedup();
    assert!(
        violations.is_empty(),
        "language readers reach into each other:\n{}",
        violations.join("\n")
    );
}
/// A pathologically nested expression is cut, not fatal.
///
/// The reader's recursion is bounded; before the bound a 500-deep
/// parenthesized value overflowed an 8 MB stack and took the process with it
/// (the ruby corpus segfaulted on one). The thread is given the stack the
/// product's main thread has, so the test measures the bound rather than the
/// harness's 2 MB default.
#[test]
fn a_deeply_nested_expression_is_bounded_not_fatal() {
    let src = format!("$x = {}1{}\n", "(".repeat(500), ")".repeat(500));
    let worker = std::thread::Builder::new()
        .stack_size(8 << 20)
        .spawn(move || {
            let cst = deep_integration::parse_file(src.as_bytes(), Lang::Ruby).expect("a tree");
            let record = deep_facts::extract(src.as_bytes(), &cst, Lang::Ruby);
            assert!(!record.symbols.is_empty());
        })
        .expect("a thread");
    worker.join().expect("the reader must not overflow the stack");
}
