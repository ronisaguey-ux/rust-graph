//! Rust and JSON facts, pinned to the records the walk writes.
//!
//! The differential gate (`tests/deep_facts.rs`) covers the languages whose
//! fixtures ship with a lexer row. Rust has neither, so its table is pinned
//! here against a source shaped like real code — a struct, a trait, an inherent
//! method, a trait impl, a call with a receiver, and a `use` with an alias —
//! and every record is asserted rather than counted: a later arm that reorders
//! a call, drops an owner or renames a key fails here.
//!
//! JSON is the other half of the decision: a data file has no definitions, no
//! calls and no imports, so the record is the module symbol and nothing else.
//! That is why `lang_for` still answers `None` for `JSON` — the CST would add
//! nothing the lexer path does not already have — and the test says so.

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
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;
use facts::{Facts, Symbol, IMPORT_MODULE};

const RUST: &str = r#"use std::collections::HashMap as Map;
use std::fmt;

pub struct Widget {
    pub name: String,
}

pub trait Draw {
    fn draw(&self, ctx: &mut Context);
}

impl Draw for Widget {
    fn draw(&self, ctx: &mut Context) {
        ctx.begin(self.name.as_str());
        render(ctx, self);
    }
}

impl Widget {
    pub fn new(name: &str) -> Self {
        Widget { name: name.to_string() }
    }
}
"#;

const JSON: &str = r#"{
  "name": "example",
  "version": "1.0.0",
  "dependencies": {
    "serde": "1.0"
  },
  "features": ["deep", "parser"]
}
"#;

fn extract(src: &str, lang: Lang) -> Facts {
    let bytes = src.as_bytes();
    let cst = deep_integration::parse_file(bytes, lang).expect("a deep parse");
    assert_eq!(cst.errors, 0, "the pinned source must parse without recovery");
    deep_facts::extract(bytes, &cst, lang)
}

/// `(key, name, owner, kind, line, end_line)` for every symbol, in walk order.
fn symbols(facts: &Facts) -> Vec<(String, String, String, u8, u32, u32)> {
    facts
        .symbols
        .iter()
        .map(|symbol| {
            (
                symbol.key.clone(),
                symbol.name.clone(),
                symbol.owner.clone(),
                symbol.kind,
                symbol.line,
                symbol.end_line,
            )
        })
        .collect()
}

fn calls(symbol: &Symbol) -> Vec<(String, u32)> {
    symbol.calls.iter().map(|call| (call.path.clone(), call.line)).collect()
}

#[test]
fn rust_a_struct_a_trait_an_impl_and_a_use_are_every_record_they_should_be() {
    let facts = extract(RUST, Lang::Rust);
    assert_eq!(facts.tag, "RS");
    assert_eq!(facts.lines, 24);

    // The module, the struct, the trait and its signature, the trait impl, the
    // inherent impl and the method each own the key a reader resolves on. An
    // `impl` is named after the type it implements, so the trait impl and the
    // inherent impl share `Widget` and the second one is disambiguated by line.
    assert_eq!(
        symbols(&facts),
        vec![
            ("<module>".into(), "".into(), "".into(), facts::KIND_MODULE, 1, 24),
            ("Widget".into(), "Widget".into(), "".into(), facts::KIND_CLASS, 4, 6),
            ("Draw".into(), "Draw".into(), "".into(), facts::KIND_CLASS, 8, 10),
            ("Draw.draw".into(), "draw".into(), "Draw".into(), facts::KIND_FUNCTION, 9, 9),
            ("Widget@12".into(), "Widget".into(), "".into(), facts::KIND_CLASS, 12, 17),
            ("Widget.draw".into(), "draw".into(), "Widget".into(), facts::KIND_FUNCTION, 13, 16),
            ("Widget@19".into(), "Widget".into(), "".into(), facts::KIND_CLASS, 19, 23),
            ("Widget.new".into(), "new".into(), "Widget".into(), facts::KIND_FUNCTION, 20, 22),
        ]
    );

    // `impl Draw for Widget` records the trait as a base.
    assert_eq!(facts.symbols[4].bases, vec!["Draw".to_string()]);

    // `self` is not a parameter and the receiver type is not a param either;
    // the names are the binders.
    assert_eq!(facts.symbols[3].params, vec!["ctx".to_string()]);
    assert_eq!(facts.symbols[5].params, vec!["ctx".to_string()]);
    assert_eq!(facts.symbols[7].params, vec!["name".to_string()]);

    // Calls carry receiver, name and the line the name is written on.
    assert_eq!(
        calls(&facts.symbols[5]),
        vec![
            ("ctx.begin".to_string(), 14),
            ("self.name.as_str".to_string(), 14),
            ("render".to_string(), 15),
        ]
    );
    assert_eq!(calls(&facts.symbols[7]), vec![("name.to_string".to_string(), 21)]);

    // The flow record: a statement that is a call is an `x` event, and the
    // receiver a call is written on is part of the form.
    assert_eq!(
        facts.symbols[5].events,
        r#"["x",14,["c",0,["n","ctx"],[["c",1,["n","self.name"],[]]]]],["x",15,["c",2,0,[["n","ctx"],["n","self"]]]]"#
    );
    // A struct literal is one event, as the one-pass lexer writes it: the brace
    // opens a value, so the struct's name and its fields stay in one form and a
    // reader is told which fields belong to which struct.
    assert_eq!(
        facts.symbols[7].events,
        r#"["x",21,["m",[["n","Widget"],["m",[["m",[["n","name"],["c",0,["n","name"],[]]]]]]]]]"#
    );

    // `use ... as ...` is one import with the local name; a plain `use` binds
    // its last segment.
    assert_eq!(
        facts
            .imports
            .iter()
            .map(|import| (import.line, import.module.clone(), import.name.clone(), import.alias.clone(), import.kind))
            .collect::<Vec<_>>(),
        vec![
            (1, "std.collections.HashMap".to_string(), String::new(), "Map".to_string(), IMPORT_MODULE),
            (2, "std.fmt".to_string(), String::new(), "fmt".to_string(), IMPORT_MODULE),
        ]
    );

    // No typed variables: `Widget { .. }` is a struct literal, not a `new`.
    assert!(facts.vars.is_empty());
}

/// P5-04: a macro invocation is one constant, not a call. `vec![1, 2]` and
/// `max!(1, 2) + 1` are merges of the macro's name and its token tree — the
/// name is not a callee, and a resolver looking for `assert_eq!` finds nothing.
/// Nested macros and macro calls in expression position are the two shapes that
/// cost files when the reader treats the name as a call, so both are pinned
/// here, and the calls the token tree really does evaluate (the `len` in
/// `v.len()`) stay calls.
#[test]
fn rust_a_macro_invocation_is_one_constant_not_a_call() {
    let source = "fn main() {\n    let v = vec![1, 2];\n    let n = vec![vec![3]];\n    println!(\"{}\", v.len());\n    let m = max!(1, 2) + 1;\n    assert_eq!(n.len(), 1);\n    dbg!(&m);\n}\n";
    let facts = extract(source, Lang::Rust);
    let main = facts.symbols.iter().find(|symbol| symbol.name == "main").expect("main");
    for name in ["vec", "max", "assert_eq", "dbg", "println"] {
        assert!(
            main.calls.iter().all(|call| call.path != name && !call.path.starts_with(&format!("{name}!"))),
            "the macro {name}! was read as a call: {:?}",
            calls(main)
        );
        assert!(
            main.events.contains(&format!("[\"n\",\"{name}\"]")),
            "the macro {name}! is missing from the events: {}",
            main.events
        );
    }
    assert!(
        main.events.matches("[\"n\",\"vec\"]").count() >= 2,
        "the nested macro lost its name: {}",
        main.events
    );
    assert!(
        main.calls.iter().any(|call| call.path.ends_with("len")),
        "a call inside a macro tree was dropped: {:?}",
        calls(main)
    );
}

#[test]
fn rust_is_eligible_and_json_is_not() {
    assert_eq!(deep_facts::lang_for("RS"), Some(Lang::Rust));
    // A data file has no symbols, calls or imports: the record would be the
    // module symbol and nothing more, so the lexer path stays the choice.
    assert_eq!(deep_facts::lang_for("JSON"), None);
}

#[test]
fn json_a_data_file_is_only_the_module_symbol() {
    let facts = extract(JSON, Lang::Json);
    assert_eq!(facts.tag, "JSON");
    assert_eq!(facts.lines, 9);

    // The only symbol is the module the walk always opens; no key, no owner,
    // no parameters, no events. A config has no definitions to name.
    assert_eq!(symbols(&facts), vec![("<module>".into(), "".into(), "".into(), facts::KIND_MODULE, 1, 9)]);
    let module = &facts.symbols[0];
    assert!(module.events.is_empty());
    assert!(module.calls.is_empty());
    assert!(module.params.is_empty());
    assert!(module.bases.is_empty());

    assert!(facts.imports.is_empty());
    assert!(facts.vars.is_empty());
}

// An `extern crate` binds a name as an event, while an `extern "C" { ... }`
// ABI block header writes no event (matching the one-pass reader).
const ABI: &str = r#"extern crate core;

extern "C" {
    fn strlen(s: *const u8) -> usize;
}
"#;

#[test]
fn rust_an_abi_block_header_and_an_extern_crate_are_events() {
    let facts = extract(ABI, Lang::Rust);
    assert_eq!(
        facts.symbols[0].events,
        r#"["x",1,["m",[["n","extern"],["n","crate"],["n","core"]]]]"#
    );

    // The declaration inside the block is still its own symbol, so reading the
    // header did not swallow the items it opens.
    assert_eq!(
        symbols(&facts),
        vec![
            ("<module>".into(), "".into(), "".into(), facts::KIND_MODULE, 1, 6),
            ("strlen".into(), "strlen".into(), "".into(), facts::KIND_FUNCTION, 4, 4),
        ]
    );
}

// `fn union` and `fn default` are names in Rust even though both words are
// keywords elsewhere: the lexer reads them as names, and the CST used to fall
// through to the return type and name the method `bool`.
const WEAK_KEYWORD_NAMES: &str = r#"struct S;

impl S {
    fn union(&self) -> bool {
        true
    }
    fn default(&self) -> bool {
        true
    }
}
"#;

// A multi-line tail expression `x == "a" || y.z("b") || y.z("c")` once wrote
// the text before the call's dot as a name atom raw: `["n","x == "a" || y"]`
// made the graph JSON unparseable. The atom is escaped now; this is the check.
const MULTILINE_TAIL: &str = "fn f() -> bool {\n    x == \"a\" || y.z(\"b\") || y.z(\"c\")\n}\n";

#[test]
fn rust_a_multiline_tail_expression_keeps_its_events_json() {
    // The validator itself rejects the atom the bug wrote.
    assert!(!is_json(r#"["n","x == "a" || y"]"#), "the unescaped atom must not pass");
    let facts = extract(MULTILINE_TAIL, Lang::Rust);
    for symbol in &facts.symbols {
        let fragment = format!("[{}]", symbol.events);
        assert!(is_json(&fragment), "{}: events are not JSON: {}", symbol.key, symbol.events);
    }
}

/// The crate has no JSON parser, so the test carries the smallest one that can
/// say "this fragment is not JSON": arrays, objects, strings with escapes,
/// numbers, true/false/null.
fn is_json(text: &str) -> bool {
    fn skip(bytes: &[u8], at: &mut usize) {
        while bytes.get(*at).is_some_and(|byte| byte.is_ascii_whitespace()) {
            *at += 1;
        }
    }
    fn string(bytes: &[u8], at: &mut usize) -> bool {
        if bytes.get(*at) != Some(&b'"') {
            return false;
        }
        *at += 1;
        while let Some(&byte) = bytes.get(*at) {
            match byte {
                b'"' => {
                    *at += 1;
                    return true;
                }
                b'\\' => *at += 2,
                byte if byte < 0x20 => return false,
                _ => *at += 1,
            }
        }
        false
    }
    fn value(bytes: &[u8], at: &mut usize) -> bool {
        skip(bytes, at);
        match bytes.get(*at) {
            Some(b'"') => string(bytes, at),
            Some(b'[') => {
                *at += 1;
                skip(bytes, at);
                if bytes.get(*at) == Some(&b']') {
                    *at += 1;
                    return true;
                }
                loop {
                    if !value(bytes, at) {
                        return false;
                    }
                    skip(bytes, at);
                    match bytes.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b']') => {
                            *at += 1;
                            return true;
                        }
                        _ => return false,
                    }
                }
            }
            Some(b'{') => {
                *at += 1;
                skip(bytes, at);
                if bytes.get(*at) == Some(&b'}') {
                    *at += 1;
                    return true;
                }
                loop {
                    if !string(bytes, at) {
                        return false;
                    }
                    skip(bytes, at);
                    if bytes.get(*at) != Some(&b':') {
                        return false;
                    }
                    *at += 1;
                    if !value(bytes, at) {
                        return false;
                    }
                    skip(bytes, at);
                    match bytes.get(*at) {
                        Some(b',') => *at += 1,
                        Some(b'}') => {
                            *at += 1;
                            return true;
                        }
                        _ => return false,
                    }
                }
            }
            Some(byte) if *byte == b'-' || byte.is_ascii_digit() => {
                while bytes.get(*at).is_some_and(|byte| matches!(byte, b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')) {
                    *at += 1;
                }
                true
            }
            Some(_) => {
                for word in ["true", "false", "null"] {
                    if bytes[*at..].starts_with(word.as_bytes()) {
                        *at += word.len();
                        return true;
                    }
                }
                false
            }
            None => false,
        }
    }
    let bytes = text.as_bytes();
    let mut at = 0;
    if !value(bytes, &mut at) {
        return false;
    }
    skip(bytes, &mut at);
    at == bytes.len()
}

#[test]
fn rust_a_weak_keyword_names_its_function() {
    let facts = extract(WEAK_KEYWORD_NAMES, Lang::Rust);
    let names: Vec<(&str, u8)> = facts
        .symbols
        .iter()
        .map(|symbol| (symbol.name.as_str(), symbol.kind))
        .collect();
    assert!(names.contains(&("union", facts::KIND_FUNCTION)), "union is not named: {names:?}");
    assert!(names.contains(&("default", facts::KIND_FUNCTION)), "default is not named: {names:?}");
    assert!(!names.iter().any(|(name, _)| *name == "bool"), "the return type named a function: {names:?}");
}
