//! Kotlin block-bodied property accessors and secondary constructors.
//!
//! 1. Block-bodied property accessors (`get() { ... }`, `set(value) { ... }`,
//!    with optional annotations, visibility/inline modifiers, return types, or
//!    typed parameters) are declarations, not calls to `get` or `set`. In the
//!    one-pass reader, treating the header before `{` as an expression
//!    statement emitted bogus `get`/`set` calls, causing the auto gate to
//!    prefer the lexer over a clean CST on valid Kotlin files. In the CST
//!    extractor, block-bodied accessors also emitted a spurious bare-accessor
//!    `m:[n:set]` event.
//! 2. Secondary constructors (`constructor(...) [: this(...) | super(...)]`)
//!    are declarations, not calls to `constructor`. The one-pass reader must
//!    skip the `constructor(...)` header while still recording delegation
//!    calls (`self`/`super`) and calls inside delegation arguments.
//! 3. Regression guards: expression-bodied `get() = expr`, bare `private set`,
//!    and real `get()`/`set(x)` calls inside function bodies remain intact.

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

use pipeline::gate::*;

use deep_integration::Lang;
use facts::Facts;

fn parse_both(source: &str) -> (Facts, Facts) {
    let language = langs::by_content("kt", source.as_bytes()).expect("a Kotlin row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Kotlin).expect("a Kotlin tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Kotlin);
    (lexer, deep)
}

fn call_targets(facts: &Facts) -> Vec<(String, u32)> {
    facts
        .symbols
        .iter()
        .flat_map(|s| s.calls.iter().map(|c| (c.path.clone(), c.line)))
        .collect()
}

fn events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.events);
    }
    out
}

#[test]
fn block_bodied_accessors_emit_no_bogus_get_set_calls_or_bare_events() {
    let source = r#"class Config {
    private var backing: Int = 0
    var count: Int
        @Synchronized
        get(): Int {
            return compute(backing)
        }
        internal set(value) {
            backing = validate(value)
        }

    var typed: String = ""
        set(next: String) {
            store(next)
        }
}
"#;
    let (lexer, deep) = parse_both(source);
    let lexer_calls = call_targets(&lexer);
    let deep_calls = call_targets(&deep);

    for bad in ["get", "set"] {
        assert!(
            !lexer_calls.iter().any(|(name, _)| name == bad),
            "lexer emitted bogus `{bad}` call: {lexer_calls:?}"
        );
        assert!(
            !deep_calls.iter().any(|(name, _)| name == bad),
            "deep emitted bogus `{bad}` call: {deep_calls:?}"
        );
    }
    for want in ["compute", "validate", "store"] {
        assert!(
            lexer_calls.iter().any(|(name, _)| name == want),
            "lexer missing body call `{want}`: {lexer_calls:?}"
        );
        assert!(
            deep_calls.iter().any(|(name, _)| name == want),
            "deep missing body call `{want}`: {deep_calls:?}"
        );
    }

    let deep_events = events(&deep);
    assert!(
        !deep_events.contains("[\"m\",[[\"n\",\"set\"]]]"),
        "deep emitted spurious bare-accessor event for block-bodied setter: {deep_events}"
    );
    assert!(
        !deep_events.contains("[\"m\",[[\"n\",\"get\"]]]"),
        "deep emitted spurious bare-accessor event for block-bodied getter: {deep_events}"
    );
}

#[test]
fn secondary_constructors_emit_no_bogus_constructor_calls() {
    let source = r#"open class Base(val msg: String?)

class Derived : Base {
    public constructor(msg: String?) : super(msg)
    @JvmOverloads
    internal constructor(code: Int, cause: Throwable? = null) : this(formatCode(code)) {
        logError(cause)
    }
    constructor() : super(null) {
        initDefault()
    }
}
"#;
    let (lexer, deep) = parse_both(source);
    let lexer_calls = call_targets(&lexer);
    let deep_calls = call_targets(&deep);

    assert!(
        !lexer_calls.iter().any(|(name, _)| name == "constructor"),
        "lexer emitted bogus `constructor` call: {lexer_calls:?}"
    );
    assert!(
        !deep_calls.iter().any(|(name, _)| name == "constructor"),
        "deep emitted bogus `constructor` call: {deep_calls:?}"
    );

    for want in ["super", "self", "formatCode", "logError", "initDefault"] {
        assert!(
            lexer_calls.iter().any(|(name, _)| name == want),
            "lexer missing expected call `{want}`: {lexer_calls:?}"
        );
        assert!(
            deep_calls.iter().any(|(name, _)| name == want),
            "deep missing expected call `{want}`: {deep_calls:?}"
        );
    }
}

#[test]
fn real_get_set_calls_inside_functions_are_preserved() {
    let source = r#"class Store {
    fun update(v: Int) {
        val current = get()
        set(v) {
            notify(current)
        }
    }
}
"#;
    let (lexer, deep) = parse_both(source);
    let lexer_calls = call_targets(&lexer);
    let deep_calls = call_targets(&deep);

    for want in ["get", "set", "notify"] {
        assert!(
            lexer_calls.iter().any(|(name, _)| name == want),
            "lexer dropped real call `{want}` inside function: {lexer_calls:?}"
        );
        assert!(
            deep_calls.iter().any(|(name, _)| name == want),
            "deep dropped real call `{want}` inside function: {deep_calls:?}"
        );
    }
}
