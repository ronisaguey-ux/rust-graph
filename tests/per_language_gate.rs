//! Per-language isolation gate: one language's longtail fixtures, one report.
//!
//! A regression in a shared pass shows up as a failure in whichever language
//! test happened to run it, so this gate walks each reader in
//! `src/deep_facts/` against only that language's fixtures and names the
//! language in every failure message. A reader with no longtail fixture
//! directory has nothing to isolate and is skipped; a fixture directory with
//! no `Lang` row fails here, so adding one is a line in this table rather than
//! a silently skipped language.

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
    names.sort();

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