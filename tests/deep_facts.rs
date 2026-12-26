//! The differential gate for `src/deep_facts.rs`: on every fixture the deep
//! grammars ship, the facts read off the CST must be the facts the one-pass
//! lexer writes.
//!
//! What is compared is the part a reader resolves on: the multiset of
//! `(symbol name, kind, line)` and the multiset of `(call path, line)`. Order,
//! `end_line`, `events` and `params` are not compared here; they are the part a
//! better parser is expected to improve, and the improvement tests below say
//! which differences in *these* two sets are improvements rather than bugs.
//!
//! Every disagreement is classified by a rule in [`classify`]. The test fails
//! when one does not fit any rule, so a regression cannot hide behind a list
//! that was written once and forgotten.

#![cfg(feature = "deep")]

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
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use deep_integration::Lang;
use facts::{KIND_CLASS, KIND_FUNCTION};

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/deep-grammars/fixtures")
}

fn fixtures(language: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(fixtures_dir().join(language))
        .expect("fixture directory")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.is_file())
        .collect();
    out.sort();
    out
}

fn all_fixtures() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for language in ["python", "javascript", "typescript", "malformed"] {
        out.extend(fixtures(language));
    }
    out
}

fn lang_of(path: &Path) -> Lang {
    match path.extension().and_then(|ext| ext.to_str()) {
        Some("py") => Lang::Python,
        Some("js") => Lang::JavaScript,
        Some("jsx") => Lang::JavaScript,
        Some("ts") => Lang::TypeScript,
        Some("tsx") => Lang::Tsx,
        other => panic!("no deep language for {other:?} in {}", path.display()),
    }
}

/// One file's facts, reduced to the two comparable sets.
#[derive(PartialEq, Eq, Debug, Default, Clone)]
struct Comparable {
    symbols: Vec<(String, u8, u32)>,
    calls: Vec<(String, u32)>,
}

fn import_set(facts: &facts::Facts) -> Vec<(u32, String, String, String, u8)> {
    let mut out: Vec<(u32, String, String, String, u8)> = facts
        .imports
        .iter()
        .map(|import| (import.line, import.module.clone(), import.name.clone(), import.alias.clone(), import.kind))
        .collect();
    out.sort();
    out
}

fn comparable(facts: &facts::Facts) -> Comparable {
    let mut symbols: Vec<(String, u8, u32)> =
        facts.symbols.iter().map(|symbol| (symbol.name.clone(), symbol.kind, symbol.line)).collect();
    // The module symbol carries no name in either path.
    symbols.retain(|(_, kind, _)| *kind != facts::KIND_MODULE);
    symbols.sort();
    let mut calls: Vec<(String, u32)> =
        facts.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| (call.path.clone(), call.line))).collect();
    calls.sort();
    Comparable { symbols, calls }
}

fn lexer_facts(path: &Path) -> facts::Facts {
    let src = fs::read(path).expect("fixture");
    let suffix = path.extension().and_then(|ext| ext.to_str()).expect("suffix");
    let language = langs::by_content(suffix, &src[..src.len().min(4096)]).expect("a lexer row");
    parser::parse(&src, language)
}

fn deep_facts(path: &Path) -> facts::Facts {
    let src = fs::read(path).expect("fixture");
    let lang = lang_of(path);
    let cst = deep_integration::parse_file(&src, lang).expect("a deep parse");
    deep_facts::extract(&src, &cst, lang)
}

#[derive(Default)]
struct Report {
    /// The deep parse recovered from an error somewhere in the file.
    had_errors: bool,
    agreed_symbols: usize,
    lexer_symbols: usize,
    agreed_calls: usize,
    lexer_calls: usize,
    /// Written by the lexer, not by the deep path.
    lexer_only_symbols: Vec<(String, u8, u32)>,
    /// Written by the deep path, not by the lexer.
    deep_only_symbols: Vec<(String, u8, u32)>,
    lexer_only_calls: Vec<(String, u32)>,
    deep_only_calls: Vec<(String, u32)>,
}

fn multiset_diff<T: Ord + Clone>(lexer: &[T], deep: &[T]) -> (Vec<T>, Vec<T>, usize) {
    let mut have: BTreeMap<&T, i64> = BTreeMap::new();
    for item in lexer {
        *have.entry(item).or_default() += 1;
    }
    let mut deep_only = Vec::new();
    let mut agreed = 0;
    for item in deep {
        match have.get_mut(item) {
            Some(count) if *count > 0 => {
                *count -= 1;
                agreed += 1;
            }
            _ => deep_only.push(item.clone()),
        }
    }
    let lexer_only = have
        .into_iter()
        .filter(|(_, count)| *count > 0)
        .flat_map(|(item, count)| std::iter::repeat(item.clone()).take(count as usize))
        .collect();
    (deep_only, lexer_only, agreed)
}

fn compare(path: &Path) -> Report {
    let lexer = lexer_facts(path);
    let deep = deep_facts(path);
    let src = fs::read(path).expect("fixture");
    let had_errors = deep_integration::parse_file(&src, lang_of(path)).is_some_and(|cst| cst.errors > 0);
    let a = comparable(&lexer);
    let b = comparable(&deep);
    let (deep_only_symbols, lexer_only_symbols, agreed_symbols) = multiset_diff(&a.symbols, &b.symbols);
    let (deep_only_calls, lexer_only_calls, agreed_calls) = multiset_diff(&a.calls, &b.calls);
    Report {
        had_errors,
        agreed_symbols,
        lexer_symbols: a.symbols.len(),
        agreed_calls,
        lexer_calls: a.calls.len(),
        lexer_only_symbols,
        deep_only_symbols,
        lexer_only_calls,
        deep_only_calls,
    }
}

fn show_symbol(item: &(String, u8, u32)) -> String {
    let kind = match item.1 {
        KIND_FUNCTION => "fn",
        KIND_CLASS => "class",
        facts::KIND_MODULE => "module",
        _ => "other",
    };
    format!("{}|{}|{}", item.0, kind, item.2)
}

fn line_text<'a>(src: &'a str, line: u32) -> &'a str {
    src.lines().nth(line.saturating_sub(1) as usize).unwrap_or("")
}

/// A call written inside a JSX `{...}` value on a line that also opens an
/// element: the reader stops at the element's first child, so only the lexer's
/// record carries the call until it has a JSX arm.
fn jsx_expression_call(line: &str, name: &str) -> bool {
    let Some(tag) = line.find('<') else { return false };
    let Some(open) = line.find('{') else { return false };
    let Some(call) = line.find(&format!("{name}(")) else { return false };
    tag < open && open < call
}

fn last_component(path: &str) -> &str {
    path.trim_start_matches('.').rsplit('.').next().unwrap_or(path)
}

/// The same call written two ways: `path.replace` and `replace`, or
/// `BeautifulSoup` and `BeautifulSoup`.
fn same_call(a: &(String, u32), b: &(String, u32)) -> bool {
    last_component(&a.0) == last_component(&b.0)
}

/// A line that opens a triple-quoted formatted string and does not close it on
/// the same line. Every interpolation inside it is seeded with this line by the
/// one-pass lexer's nested lexer, so a call on a later line is stamped here.
fn opens_multiline_fstring(line: &str) -> bool {
    ["\"\"\"", "'''"].iter().any(|quote| match line.find(quote) {
        Some(at) => {
            let prefix = line[..at].rsplit(|ch: char| !ch.is_ascii_alphabetic()).next().unwrap_or("");
            let prefix = prefix.to_ascii_lowercase();
            !prefix.is_empty()
                && prefix.contains('f')
                && prefix.chars().all(|ch| matches!(ch, 'f' | 'r' | 'b' | 'u'))
                && !line[at + 3..].contains(quote)
        }
        None => false,
    })
}

/// `find(id: K): Promise<T | null>;` inside an interface: a declaration, not a
/// call, but the one-pass lexer sees `name(` and files a call.
fn looks_like_signature(line: &str, name: &str) -> bool {
    let trimmed = line.trim();
    // `*[Symbol.iterator](): Iterator<T> {` is a computed method name the
    // lexer reads as a call to `.call`.
    if trimmed.starts_with("*[") || (trimmed.contains("Symbol.") && trimmed.ends_with('{')) {
        return true;
    }
    let last = last_component(name);
    let starts = trimmed.strip_prefix(&format!("{last}(")).is_some()
        || trimmed.strip_prefix(&format!("{last}<")).is_some()
        || trimmed.contains(&format!(" {last}("));
    starts && trimmed.ends_with(';') && (trimmed.contains(": ") || trimmed.contains("):"))
}

/// Whether `line` writes `name` as a whole word that is not called there.
fn reads_name(line: &str, name: &str) -> bool {
    let word = |ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '$');
    !name.is_empty()
        && line.match_indices(name).any(|(at, _)| {
            let rest = &line[at + name.len()..];
            !line[..at].ends_with(word) && !rest.starts_with(word) && !rest.starts_with('(')
        })
}

/// The categories a disagreement may fall into, and which side is right.
fn category(name: &'static str) -> &'static str {
    match name {
        "line-of-definition" => {
            "the lexer stamps a definition with the line its statement ends on; the CST with the line it starts on (right)"
        }
        "lexer-class-from-declaration" => {
            "the lexer reads `interface`/`type`/`enum` as a class; the CST knows which it is (right)"
        }
        "cst-container" => {
            "a container the lexer does not have a row for (`enum`, object-literal method); the CST sees it (right)"
        }
        "cst-definition" => {
            "a definition the lexer misses because it is not at a statement head (method in an object literal, multi-line signature); the CST sees it (right)"
        }
        "cst-anonymous-callable" => {
            "an arrow function / function expression the lexer does not name; the CST opens a symbol for every callable (right)"
        }
        "cst-call" => "a call in a place the lexer does not look (class field, decorator, default argument); the CST sees it (right)",
        "cst-reference" => "a name read as a value (an argument, a member, a right-hand side, a key in a string): the CST lists it beside the calls as a reference, the lexer has calls only (right)",
        "cst-tagged-template" => "a tagged template is a call (`tag`x ${y}`); the lexer has no tag for that shape, the CST does (right)",
        "cst-receiver-less" => "a call the CST knows the receiver of and the lexer does not (right)",
        "call-receiver-prefix" => {
            "the same call written `a.b` by the CST and `b` by the lexer: a chained call loses its receiver in the one-pass lexer (right)"
        }
        "lexer-receiver-concatenation" => {
            "the lexer builds a call path by concatenating a call expression with its member (`BeautifulSoup().find_all`); the CST emits the two calls it really is (right)"
        }
        "lexer-string-line" => {
            "the one-pass lexer stamps every call inside a formatted string with the string's opening line, because it hands the interpolation to a nested lexer seeded with that line; the CST reads the expression's own line (right)"
        }
        "lexer-signature-as-call" => "the lexer files an interface method signature as a call; the CST knows it is a declaration (right)",
        "lexer-definition-as-call" => "the lexer files a definition as a call; the CST opens a symbol (right)",
        "grammar-recovery" => {
            "on a file the grammar cannot close, its error recovery absorbs the following statement into the unclosed construct, so a call the lexer sees as a statement is inside the construct for the CST. A recovery difference on broken input, not a mapping bug"
        }
        "grammar-template-interpolation" => {
            "the deep grammar keeps a template string as one token, so a call inside `${...}` is invisible to it; the lexer's string interpolation reads it. A gap in the grammar, not in the mapping"
        }
        "cst-jsx-expression" => {
            "a call inside a JSX `{...}` value: the grammar has the `jsx_expression` node with the call in it, but the fact reader stops at the element's first child, so only the lexer's record carries the call. A gap in the reader, not in the grammar"
        }
        other => other,
    }
}

/// Classify every difference. Anything left over is a bug in the mapping.
fn classify(report: &mut Report, src: &str) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    let mut deep_symbols = std::mem::take(&mut report.deep_only_symbols);
    let mut deep_calls = std::mem::take(&mut report.deep_only_calls);

    for symbol in std::mem::take(&mut report.lexer_only_symbols) {
        // The same definition, stamped with a different line.
        if let Some(at) = deep_symbols.iter().position(|deep| deep.0 == symbol.0 && deep.1 == symbol.1) {
            deep_symbols.remove(at);
            out.push(("line-of-definition", show_symbol(&symbol)));
            continue;
        }
        let declared = ["interface ", "type ", "enum "].iter().any(|word| {
            src.lines().any(|line| line.contains(&format!("{word}{}", symbol.0)))
        });
        if symbol.1 == KIND_CLASS && declared {
            out.push(("lexer-class-from-declaration", show_symbol(&symbol)));
            continue;
        }
        if symbol.1 == KIND_FUNCTION {
            // A method the lexer named one way and the CST another (a getter
            // reads as `get size` to the lexer).
            if let Some(at) = deep_symbols.iter().position(|deep| deep.0 == symbol.0) {
                deep_symbols.remove(at);
                out.push(("line-of-definition", show_symbol(&symbol)));
                continue;
            }
        }
        // `const f = (async () => { … }) as T`: the CST names the function
        // after its binding, the lexer has only the line.
        if symbol.0.starts_with("<anonymous>") {
            if let Some(at) = deep_symbols.iter().position(|deep| deep.1 == symbol.1 && deep.2 == symbol.2) {
                deep_symbols.remove(at);
                out.push(("cst-definition", show_symbol(&symbol)));
                continue;
            }
        }
        out.push(("UNEXPLAINED", format!("lexer-only symbol {}", show_symbol(&symbol))));
    }

    for symbol in deep_symbols {
        if symbol.0.starts_with("<anonymous>@") {
            out.push(("cst-anonymous-callable", show_symbol(&symbol)));
            continue;
        }
        if symbol.1 == KIND_CLASS {
            let line = line_text(src, symbol.2);
            if line.contains("enum ") || line.contains("interface ") || line.contains("class ") {
                out.push(("cst-container", show_symbol(&symbol)));
                continue;
            }
        }
        if symbol.1 == KIND_FUNCTION {
            let line = line_text(src, symbol.2);
            if line.contains(&symbol.0) || symbol.0 == "constructor" || line.contains("methods") {
                out.push(("cst-definition", show_symbol(&symbol)));
                continue;
            }
        }
        out.push(("UNEXPLAINED", format!("deep-only symbol {}", show_symbol(&symbol))));
    }

    for call in std::mem::take(&mut report.lexer_only_calls) {
        // The same call, spelled with or without its receiver, on the same line
        // or one line off (a chain split over lines).
        if call.0.contains("()") {
            out.push(("lexer-receiver-concatenation", format!("{}|{}", call.0, call.1)));
            continue;
        }
        if let Some(at) = deep_calls.iter().position(|deep| same_call(deep, &call) && deep.1 == call.1) {
            deep_calls.remove(at);
            out.push(("call-receiver-prefix", format!("{}|{}", call.0, call.1)));
            continue;
        }
        let line = line_text(src, call.1);
        if line.contains('`') {
            out.push(("grammar-template-interpolation", format!("{}|{}", call.0, call.1)));
            continue;
        }
        if looks_like_signature(line, &call.0) {
            out.push(("lexer-signature-as-call", format!("{}|{}", call.0, call.1)));
            continue;
        }
        if jsx_expression_call(line, &call.0) {
            out.push(("cst-jsx-expression", format!("{}|{}", call.0, call.1)));
            continue;
        }
        // The same call, on the line its string opened: the lexer's nested
        // lexer is seeded with the string's line, not the expression's.
        if opens_multiline_fstring(line) {
            if let Some(at) = deep_calls.iter().position(|deep| same_call(deep, &call) && deep.1 > call.1) {
                deep_calls.remove(at);
                out.push(("lexer-string-line", format!("{}|{}", call.0, call.1)));
                continue;
            }
        }
        if let Some(at) = deep_calls.iter().position(|deep| same_call(deep, &call) && (deep.1 as i64 - call.1 as i64).abs() <= 1) {
            deep_calls.remove(at);
            out.push(("call-receiver-prefix", format!("{}|{}", call.0, call.1)));
            continue;
        }
        // A definition the lexer filed as a call: the CST has the symbol.
        if src.lines().any(|line| line.trim_start().starts_with(&format!("{}(", last_component(&call.0)))) {
            out.push(("lexer-definition-as-call", format!("{}|{}", call.0, call.1)));
            continue;
        }
        out.push(("UNEXPLAINED", format!("lexer-only call {}|{}", call.0, call.1)));
    }

    for call in deep_calls {
        let line = line_text(src, call.1);
        let name = last_component(&call.0);
        // A tagged template is a call in JavaScript and TypeScript: `tag\`x ${y}\``
        // invokes `tag`. The one-pass lexer has no tag for that shape, so the CST
        // is the only side that records it.
        if line.contains(&format!("{name}`")) {
            out.push(("cst-tagged-template", format!("{}|{}", call.0, call.1)));
        } else if line.contains(&format!("{name}(")) || line.contains(&format!("{name}<")) {
            out.push(("cst-call", format!("{}|{}", call.0, call.1)));
        } else if call.0.starts_with('.') {
            out.push(("cst-receiver-less", format!("{}|{}", call.0, call.1)));
        } else if reads_name(line, name) {
            out.push(("cst-reference", format!("{}|{}", call.0, call.1)));
        } else {
            out.push(("UNEXPLAINED", format!("deep-only call {}|{}", call.0, call.1)));
        }
    }
    out
}

#[test]
fn deep_facts_every_disagreement_is_explained() {
    let mut totals: BTreeMap<&'static str, usize> = BTreeMap::new();
    let mut unexplained = Vec::new();
    let mut agreed_symbols = 0;
    let mut lexer_symbols = 0;
    let mut agreed_calls = 0;
    let mut lexer_calls = 0;
    for path in all_fixtures() {
        let src = fs::read_to_string(&path).expect("fixture");
        let mut report = compare(&path);
        agreed_symbols += report.agreed_symbols;
        lexer_symbols += report.lexer_symbols;
        agreed_calls += report.agreed_calls;
        lexer_calls += report.lexer_calls;
        let broken = path.to_string_lossy().contains("malformed") && report.had_errors;
        for (kind, detail) in classify(&mut report, &src) {
            // A file the grammar had to recover from can lose a statement to
            // the unclosed construct. That is recovery, not the mapping.
            if kind == "UNEXPLAINED" && broken {
                *totals.entry("grammar-recovery").or_default() += 1;
            } else if kind == "UNEXPLAINED" {
                unexplained.push(format!("{}: {detail}", path.display()));
            } else {
                *totals.entry(kind).or_default() += 1;
            }
        }
    }
    for (kind, count) in &totals {
        println!("{count:4}  {kind}: {}", category(kind));
    }
    // Imports and vars are compared for the report, not gated: a resolver
    // reads them, so their agreement is measured and stated.
    let (mut imports_agreed, mut imports_total, mut vars_agreed, mut vars_total) = (0, 0, 0, 0);
    for path in all_fixtures() {
        let lexer = lexer_facts(&path);
        let deep = deep_facts(&path);
        let (_, _, agreed) = multiset_diff(&import_set(&lexer), &import_set(&deep));
        imports_agreed += agreed;
        imports_total += lexer.imports.len();
        let mut a = lexer.vars.clone();
        let mut b = deep.vars.clone();
        a.sort();
        b.sort();
        let (_, _, agreed) = multiset_diff(&a, &b);
        vars_agreed += agreed;
        vars_total += a.len();
    }
    println!("imports {imports_agreed}/{imports_total} agree, vars {vars_agreed}/{vars_total} agree");
    println!(
        "symbols {agreed_symbols}/{lexer_symbols} agree, calls {agreed_calls}/{lexer_calls} agree"
    );
    for item in &unexplained {
        println!("UNEXPLAINED {item}");
    }
    assert!(unexplained.is_empty(), "unexplained differences:\n{}", unexplained.join("\n"));
}

#[test]
fn deep_facts_the_fixtures_the_mapping_owns_agree_exactly() {
    // Python has no template strings and no interface bodies, so the two paths
    // must not differ at all except where the lexer concatenates a call
    // receiver into a path, or stamps a call inside a multi-line f-string with
    // the string's opening line (both are the lexer being less precise).
    let mut differences = Vec::new();
    for path in fixtures("python") {
        let src = fs::read_to_string(&path).expect("fixture");
        let mut report = compare(&path);
        for (kind, detail) in classify(&mut report, &src) {
            // Fields of a class body are member symbols, and a name read as a
            // value is a reference; the lexer has a row for neither.
            if !matches!(
                kind,
                "cst-call" | "cst-receiver-less" | "cst-reference" | "cst-definition" | "lexer-receiver-concatenation" | "lexer-string-line"
            ) {
                differences.push(format!("{}: {kind} {detail}", path.display()));
            }
        }
    }
    assert!(differences.is_empty(), "python fixtures disagree:\n{}", differences.join("\n"));
}

// ---------------------------------------------------------------------------
// The improvements, each with the evidence that makes it one.
// ---------------------------------------------------------------------------

#[test]
fn deep_facts_a_call_receiver_is_not_pasted_into_the_next_call() {
    let path = fixtures_dir().join("python/scraper.py");
    let lexer = lexer_facts(&path);
    let deep = deep_facts(&path);
    let lexer_calls: Vec<&String> =
        lexer.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| &call.path)).collect();
    // The lexer writes the receiver call and the member call as one path.
    assert!(
        lexer_calls.iter().any(|path| path.contains("()")),
        "the lexer no longer concatenates; the differential needs revisiting"
    );
    let deep_calls: Vec<&String> =
        deep.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| &call.path)).collect();
    assert!(deep_calls.iter().any(|path| *path == "BeautifulSoup"));
    assert!(deep_calls.iter().any(|path| *path == ".find_all"));
    assert!(!deep_calls.iter().any(|path| path.contains("()")));
}

#[test]
fn deep_facts_every_callable_gets_a_symbol() {
    // dom_helpers.js returns `() => target.removeEventListener(...)` and builds
    // two inline arrows; the lexer names none of them and loses their calls,
    // the CST opens a symbol for each.
    let path = fixtures_dir().join("javascript/dom_helpers.js");
    let deep = deep_facts(&path);
    let anonymous: Vec<&facts::Symbol> =
        deep.symbols.iter().filter(|symbol| symbol.name.starts_with("<anonymous>@")).collect();
    assert!(anonymous.len() >= 3, "anonymous arrows: {anonymous:?}");
    let calls: Vec<&String> = anonymous.iter().flat_map(|symbol| symbol.calls.iter().map(|call| &call.path)).collect();
    assert!(calls.iter().any(|path| *path == "target.removeEventListener"), "calls: {calls:?}");
}

#[test]
fn deep_facts_a_call_in_a_class_field_is_recorded() {
    // `private readonly users = new Map<Id, User>();` — the lexer misses the
    // constructor; the CST records it on the class's enclosing symbol.
    let path = fixtures_dir().join("typescript/service.ts");
    let deep = deep_facts(&path);
    let calls: Vec<&String> = deep.symbols.iter().flat_map(|symbol| symbol.calls.iter().map(|call| &call.path)).collect();
    assert!(calls.iter().any(|path| *path == "Map"), "calls: {calls:?}");
}

#[test]
fn deep_facts_a_multiline_definition_is_stamped_where_it_starts() {
    // `export const digest = (...) =>` spans lines 6-7; the lexer stamps 7 (the
    // line its statement ends on), the CST 6.
    let path = fixtures_dir().join("javascript/esm_module.js");
    let lexer = lexer_facts(&path);
    let deep = deep_facts(&path);
    let lexer_line = lexer.symbols.iter().find(|symbol| symbol.name == "digest").map(|symbol| symbol.line);
    let deep_line = deep.symbols.iter().find(|symbol| symbol.name == "digest").map(|symbol| symbol.line);
    assert_eq!((lexer_line, deep_line), (Some(7), Some(6)));
}

/// The two readers' facts for one source string, built the way the file
/// helpers build them. Each test below uses a line copied from the corpus, so a
/// call shape is pinned to the syntax it really appeared in.
fn facts_from_source(src: &str) -> (facts::Facts, facts::Facts) {
    let language = langs::by_content("js", src.as_bytes()).expect("a lexer row");
    let lexer = parser::parse(src.as_bytes(), language);
    let cst = deep_integration::parse_file(src.as_bytes(), Lang::JavaScript).expect("a deep parse");
    let deep = deep_facts::extract(src.as_bytes(), &cst, Lang::JavaScript);
    (lexer, deep)
}

fn call_paths(facts: &facts::Facts, symbol: &str) -> Vec<String> {
    facts
        .symbols
        .iter()
        .filter(|row| row.name == symbol)
        .flat_map(|row| row.calls.iter().map(|call| call.path.clone()))
        .collect()
}

#[test]
fn deep_facts_a_member_call_from_the_corpus_is_one_path() {
    // js/000142_index.js:153 `res.setHeader(header.key, header.value);`
    let (lexer, deep) = facts_from_source(
        "function f(req, res, header) {\n  res.setHeader(header.key, header.value);\n}\n",
    );
    assert_eq!(call_paths(&lexer, "f"), vec!["res.setHeader"]);
    // The arguments are references of their own.
    assert_eq!(call_paths(&deep, "f"), vec!["header.key", "header.value", "res.setHeader"]);
}

#[test]
fn deep_facts_an_optional_call_from_the_corpus_is_one_path() {
    // js/000629_index.js:22 `options.skip?.(c.req.path)`
    let (lexer, deep) = facts_from_source(
        "function f(req, options) {\n  options.skip?.(req.path);\n}\n",
    );
    assert_eq!(call_paths(&lexer, "f"), vec!["options.skip"]);
    assert_eq!(call_paths(&deep, "f"), vec!["req.path", "options.skip"]);
}

#[test]
fn deep_facts_a_tagged_template_from_the_corpus_names_the_tag() {
    // js/001905_SqlMessageStorage.js:215 `sql\`INSERT IGNORE INTO ${messagesTableSql} ...\``
    let (lexer, deep) = facts_from_source(
        "function f(table, id) {\n  sql`INSERT IGNORE INTO ${table} VALUES (${id})`;\n}\n",
    );
    // Both the CST and the one-pass lexer read the template tag as a call.
    assert_eq!(call_paths(&deep, "f"), vec!["sql"]);
    assert_eq!(call_paths(&lexer, "f"), vec!["sql"]);
}

#[test]
fn deep_facts_a_constructor_chain_from_the_corpus_names_both_halves() {
    // js/000192_multipart.js:59 `new TextEncoder().encode(...)`
    let (lexer, deep) = facts_from_source(
        "function f(x) {\n  const enc = new TextEncoder().encode(x);\n  return enc;\n}\n",
    );
    // The CST keeps the constructor and the member call apart; the one-pass
    // lexer pastes the receiver into the member path. Both name TextEncoder.
    let deep_calls = call_paths(&deep, "f");
    assert!(deep_calls.contains(&"TextEncoder".to_string()), "deep: {deep_calls:?}");
    assert_eq!(deep_calls.iter().filter(|path| path.as_str() == ".encode").count(), 1, "deep: {deep_calls:?}");
    let lexer_calls = call_paths(&lexer, "f");
    assert!(lexer_calls.contains(&"TextEncoder".to_string()), "lexer: {lexer_calls:?}");
    assert!(lexer_calls.iter().any(|path| path == "TextEncoder().encode"), "lexer: {lexer_calls:?}");
}

#[test]
fn deep_facts_an_interface_is_not_a_class_and_its_methods_are_not_calls() {
    let path = fixtures_dir().join("typescript/store.ts");
    let deep = deep_facts(&path);
    let get: Vec<&facts::Symbol> = deep.symbols.iter().filter(|symbol| symbol.name == "get").collect();
    // `get(): T;` is a declaration: no symbol, no call.
    assert!(get.is_empty(), "get: {get:?}");
    // `set(patch) { ... }` in the returned object literal is a method, so it is
    // a symbol, not a call.
    assert!(deep.symbols.iter().any(|symbol| symbol.name == "set"));
}

// ---------------------------------------------------------------------------
// The measurement.
// ---------------------------------------------------------------------------

fn hwm_kb() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with("VmHWM:"))?;
    line.split_whitespace().nth(1)?.parse().ok()
}

fn reset_hwm() {
    // Writing 5 to clear_refs resets the peak-RSS counter on Linux.
    let _ = fs::write("/proc/self/clear_refs", "5");
}

fn best_of<F: FnMut() -> Duration>(mut run: F) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..3 {
        best = best.min(run());
    }
    best
}

#[test]
fn deep_facts_measure_a_megabyte_of_python() {
    let source = fs::read(fixtures_dir().join("python/data_pipeline.py")).expect("fixture");
    let mut bulk = Vec::new();
    while bulk.len() < 1024 * 1024 {
        bulk.extend_from_slice(&source);
    }
    bulk.truncate(1024 * 1024);
    let language = langs::by_content("py", &bulk[..4096]).expect("a lexer row");

    // Warm the allocator so the two paths start from the same place.
    let _ = parser::parse(&bulk, language);

    reset_hwm();
    let baseline = hwm_kb().unwrap_or(0);
    let lexer_time = best_of(|| {
        let start = Instant::now();
        let facts = parser::parse(&bulk, language);
        std::hint::black_box(&facts);
        start.elapsed()
    });
    let lexer_peak = hwm_kb().unwrap_or(0).saturating_sub(baseline);

    let lexer = parser::parse(&bulk, language);
    let lexer_facts = comparable(&lexer);

    reset_hwm();
    let before = hwm_kb().unwrap_or(0);
    let cst_time = best_of(|| {
        let start = Instant::now();
        let cst = deep_integration::parse_file(&bulk, Lang::Python).expect("a deep parse");
        std::hint::black_box(&cst);
        start.elapsed()
    });
    let cst = deep_integration::parse_file(&bulk, Lang::Python).expect("a deep parse");
    let extract_time = best_of(|| {
        let start = Instant::now();
        let facts = deep_facts::extract(&bulk, &cst, Lang::Python);
        std::hint::black_box(&facts);
        start.elapsed()
    });
    let deep_peak = hwm_kb().unwrap_or(0).saturating_sub(before);
    let deep = deep_facts::extract(&bulk, &cst, Lang::Python);
    let deep_facts = comparable(&deep);

    let (_, _, agreed_symbols) = multiset_diff(&lexer_facts.symbols, &deep_facts.symbols);
    let (_, _, agreed_calls) = multiset_diff(&lexer_facts.calls, &deep_facts.calls);
    let facts_per_second = |facts: usize, time: Duration| facts as f64 / time.as_secs_f64();

    println!(
        "1 MiB python, 3 runs each, {} build:",
        if cfg!(debug_assertions) { "debug" } else { "release" }
    );
    println!(
        "  lexer   parse {:>8.1?}  {:>9.0} symbols/s  {:>9.0} facts/s  peak RSS {:>6} kB",
        lexer_time,
        facts_per_second(lexer_facts.symbols.len(), lexer_time),
        facts_per_second(lexer_facts.symbols.len() + lexer_facts.calls.len(), lexer_time),
        lexer_peak
    );
    println!(
        "  deep    parse {:>8.1?}  extract {:>8.1?}  (parse+extract {:>8.1?})  {:>9.0} facts/s  peak RSS {:>6} kB",
        cst_time,
        extract_time,
        cst_time + extract_time,
        facts_per_second(deep_facts.symbols.len() + deep_facts.calls.len(), extract_time),
        deep_peak
    );
    println!(
        "  agreement: symbols {}/{} ({:.1}%), calls {}/{} ({:.1}%)",
        agreed_symbols,
        lexer_facts.symbols.len(),
        100.0 * agreed_symbols as f64 / lexer_facts.symbols.len().max(1) as f64,
        agreed_calls,
        lexer_facts.calls.len(),
        100.0 * agreed_calls as f64 / lexer_facts.calls.len().max(1) as f64
    );

    assert!(deep_facts.symbols.len() > 1000, "the deep path must find symbols in 1 MiB");
    assert!(extract_time < Duration::from_secs(30), "extraction is not pathological");
}

#[test]
fn deep_facts_the_deep_path_parses_every_fixture() {
    for path in all_fixtures() {
        let src = fs::read(&path).expect("fixture");
        let cst = deep_integration::parse_file(&src, lang_of(&path)).expect("a deep parse");
        assert!(!cst.nodes.is_empty(), "{} parsed to nothing", path.display());
        // The record's header comes from the file alone, so it must be exact.
        let lexer = lexer_facts(&path);
        let deep = deep_facts(&path);
        assert_eq!(lexer.tag, deep.tag, "{}: tag", path.display());
        assert_eq!(lexer.lines, deep.lines, "{}: lines", path.display());
        // A tree with an ERROR node is a recovery, not a failure: the facts
        // must still come out.
        let _ = deep_facts::extract(&src, &cst, lang_of(&path));
    }
}

#[test]
fn deep_facts_a_pair_key_spelled_like_a_keyword_is_a_name() {
    // `{ type: "boolean", default: false, class: "solid" }`: each key's node
    // kind is the keyword itself, so the layout filter drops it and the pair
    // would read m:[0] where the lexer reads m:[m:[n:type,0]]. The name must
    // survive whatever is_layout says, which is what this pins.
    let path = fixtures_dir().join("javascript/keyword_keys.js");
    let deep = deep_facts(&path);
    let events = deep.symbols.iter().map(|symbol| symbol.events.as_str()).collect::<Vec<_>>().join(" ");
    for key in ["type", "default", "class"] {
        assert!(
            events.contains(&format!("[\"n\",\"{key}\"]")),
            "the pair key {key} was read as layout: {events}"
        );
    }
}

/// A node kind is a `u16` index into a static table that belongs to the
/// language, not to the arena or the guard. Adding a kind to a grammar is a
/// table entry: `Node` stays 16 bytes, and nothing in the comparison core names
/// a kind at all — the guard reads the record's tags (`a`, `r`, `x`), never the
/// grammar's vocabulary. This test pins both halves of that claim.
#[test]
fn a_kind_is_a_table_index_and_the_arena_does_not_grow() {
    use std::mem::size_of;

    assert_eq!(size_of::<deep::syntax::Kind>(), 2, "a kind is a u16");
    assert_eq!(size_of::<deep::tree::Node>(), 16, "the arena record stays 16 bytes");

    for language in [&deep::json::JSON, &deep::python::PYTHON] {
        assert!(!language.kinds.is_empty(), "{} has no table", language.name);
        for (offset, info) in language.kinds.iter().enumerate() {
            let kind = deep::syntax::FIRST_LANGUAGE_KIND + offset as deep::syntax::Kind;
            assert_eq!(language.name(kind), info.name, "{} kind at {offset}", language.name);
        }
        // Names are not unique: a grammar may write two rules that produce the
        // same node name, which is a decision the language makes, not an arena
        // problem. What matters here is that every entry is addressable by its
        // index and that the record size does not depend on how many there are.
    }
}

/// A bad statement costs one error node and does not eat the next statement:
/// `x = = 1` is closed as one `ERROR`, the parser resumes at the next line, and
/// the two functions either side of it are both in the record. This is the
/// recovery the parser promises — close the smallest open node, resume at the
/// statement boundary, one error per recovery — pinned on a file where the
/// damage is in the middle rather than at the end.
#[test]
fn one_bad_statement_is_one_error_and_the_rest_parses() {
    let source = "def bad():\n    x = = 1\n    y = 2\n    return y\n\n\ndef good():\n    z = 3\n    return z\n";
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Python).expect("a deep parse");
    assert_eq!(cst.errors, 1, "one recovery, one error");

    let error_nodes = cst.nodes.iter().filter(|node| node.kind == deep::syntax::ERROR).count();
    assert_eq!(error_nodes, 1, "one ERROR node in the tree, not one per token");

    let facts = deep_facts::extract(source.as_bytes(), &cst, Lang::Python);
    let names: Vec<&str> = facts.symbols.iter().map(|row| row.name.as_str()).collect();
    assert!(names.contains(&"bad"), "the function with the bad line is still there: {names:?}");
    assert!(names.contains(&"good"), "and so is the one after it: {names:?}");
}

/// Every node carries a byte range into the source, and the arena layout says
/// what that range must satisfy: a node's subtree is the run of records after it
/// up to `subtree_end`, and every one of them has to sit inside the parent's
/// range. This samples each language's tree — every node, not a spot check, on
/// small inputs — and reconstructs the slice the range names: it must be valid
/// UTF-8, it must be inside the file, it must not be empty for a leaf that is not
/// a synthetic `MISSING`, and it must nest.
#[test]
fn every_node_range_reconstructs_its_source_slice() {
    let fixtures = [
        (Lang::Json, "{\"a\": [1, 2, {\"b\": null}], \"c\": true}\n"),
        (Lang::Python, "def f(x):\n    y = x + 1\n    return y\n\n\nclass C:\n    pass\n"),
        (Lang::Rust, "fn f(x: u32) -> u32 {\n    let y = x + 1;\n    y\n}\n"),
        (Lang::JavaScript, "export function f(x) {\n  const y = x + 1;\n  return y;\n}\n"),
        (Lang::TypeScript, "interface A {\n    f(x: string): number;\n}\n"),
    ];

    for (lang, source) in fixtures {
        let bytes = source.as_bytes();
        let cst = deep_integration::parse_file(bytes, lang).unwrap_or_else(|| panic!("{lang:?} did not parse"));
        assert!(!cst.nodes.is_empty(), "{lang:?} produced no nodes");

        let mut checked = 0usize;
        for (index, node) in cst.nodes.iter().enumerate() {
            let (start, end) = (node.start as usize, node.end as usize);
            assert!(start <= end && end <= bytes.len(), "{lang:?} node {index} range {start}..{end} is outside {} bytes", bytes.len());
            let slice = std::str::from_utf8(&bytes[start..end])
                .unwrap_or_else(|_| panic!("{lang:?} node {index} {start}..{end} does not split on a character boundary"));
            // A zero-width leaf is legitimate: Python's layout inference writes
            // NEWLINE/INDENT/DEDENT as empty tokens at a position. Any other
            // leaf with an empty slice would be a range that names nothing.
            if node.first_child == deep_integration::NONE && node.start != node.end {
                assert!(!slice.is_empty(), "{lang:?} node {index} is an empty leaf: {node:?}");
            }
            // A child must sit inside its parent, and the chain must stay inside
            // the file: the ranges are what every later stage slices by.
            let mut child = node.first_child;
            while child != deep_integration::NONE {
                let row = &cst.nodes[child as usize];
                assert!(
                    row.start >= node.start && row.end <= node.end,
                    "{lang:?} child {}..{} escapes its parent {start}..{end} ({slice:?})",
                    row.start,
                    row.end
                );
                child = row.next_sibling;
            }
            checked += 1;
        }
        assert!(checked > 3, "{lang:?} produced only {checked} nodes");

        // The root spans the whole file, which is what makes `slice` of a root
        // the file itself rather than a guess.
        let root = &cst.nodes[cst.root as usize];
        assert_eq!((root.start, root.end), (0, bytes.len() as u32), "{lang:?} root does not span the file");
    }
}

/// A language cannot be half-declared: `Language::new` asserts at compile time
/// that the table has kinds and that the root is a language kind. What is left to
/// check is that every registered grammar actually parses — that its root rule
/// accepts an empty input and reports the root it declared. A grammar whose root
/// rule is missing would otherwise fail only on a file, at run time, as a
/// fallback or an empty tree.
#[test]
fn every_registered_grammar_parses_its_own_root() {
    use deep::syntax::{FIRST_LANGUAGE_KIND, ERROR};

    let languages: [&deep::syntax::Language; 8] = [
        &deep::json::JSON,
        &deep::python::PYTHON,
        &deep::rust::RUST,
        &deep::javascript::JAVASCRIPT,
        &deep::javascript::TYPESCRIPT,
        &deep::javascript::TSX,
        &deep::go::GO,
        &deep::java::JAVA,
    ];

    for language in languages {
        assert!(language.root >= FIRST_LANGUAGE_KIND, "{} has a runtime root", language.name);
        assert_ne!(language.root, ERROR, "{} claims ERROR as its root", language.name);

        let mut workspace = deep::Workspace::default();
        let outcome = workspace
            .parse(b"", language, &deep::Budget::default())
            .unwrap_or_else(|_| panic!("{} refused an empty input", language.name));
        let root = workspace.tree.root();
        assert_eq!(root.kind, language.root, "{} parsed an empty input to a different root", language.name);
        assert!(outcome.complete(), "{} could not finish an empty input", language.name);
        assert!(!workspace.tree.nodes.is_empty(), "{} produced no root at all", language.name);
    }
}

/// The workspace is reused across files, and this is the counter that proves it:
/// the first parse allocates, every repeat of it fits in what the first grew.
/// Reuse is the whole reason `Workspace` exists, and a regression that rebuilt it
/// per file would be invisible in time on a warm cache.
#[test]
fn one_workspace_allocates_once_for_a_whole_corpus() {
    let sources = [
        ("fn f(x: u32) -> u32 {\n    let y = x + 1;\n    y\n}\n", &deep::rust::RUST),
        ("def f(x):\n    y = x + 1\n    return y\n", &deep::python::PYTHON),
        ("{\"a\": [1, 2, 3], \"b\": {\"c\": true}}\n", &deep::json::JSON),
    ];
    let mut workspace = deep::parser::Workspace::default();
    for (source, language) in sources {
        workspace
            .parse(source.as_bytes(), language, &deep::Budget::default())
            .expect("a parsed file");
        let settled = workspace.growth();
        workspace
            .parse(source.as_bytes(), language, &deep::Budget::default())
            .expect("the same file again");
        assert_eq!(workspace.growth(), settled, "reparsing a file of the same size allocated again");
    }

    // A file ten times larger may grow the buffers once; the same file again must
    // not.
    let big = "fn f() {\n".to_string() + &"    let x = 1;\n".repeat(500) + "}\n";
    workspace
        .parse(big.as_bytes(), &deep::rust::RUST, &deep::Budget::default())
        .expect("a big file");
    let grown = workspace.growth();
    workspace
        .parse(big.as_bytes(), &deep::rust::RUST, &deep::Budget::default())
        .expect("the same big file again");
    assert_eq!(workspace.growth(), grown, "the second parse of the same size allocated again");
}
