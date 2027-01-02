//! Kotlin script blocks and standalone trailing-lambda statements.
//!
//! 1. Top-level script statements (`plugins { ... }`, `kotlin { ... }`) must
//!    emit `["n", name]` directly rather than a singleton `["m", [["n", name]]]`.
//! 2. Standalone trailing-lambda statements (`doFirst { ... }`,
//!    `configurations.all { ... }`, `tasks.register("x") { ... }`) must record
//!    only the call head in the outer statement event (the walk descends into
//!    the lambda and emits each inner statement once), while preserving all
//!    calls and leaving value-position / `.let` / `?.` / labeled lambdas intact.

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

fn events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.events);
    }
    out
}

fn call_names(facts: &Facts) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for symbol in &facts.symbols {
        for call in &symbol.calls {
            out.push((call.path.clone(), call.line));
        }
    }
    out
}

fn both(source: &str) -> (Facts, Facts) {
    let language = langs::by_content("kt", source.as_bytes()).expect("a Kotlin row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Kotlin).expect("a Kotlin tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Kotlin);
    (lexer, deep)
}

#[test]
fn script_block_emits_plain_name_not_singleton_merge() {
    let source = "plugins {\n    kotlin(\"jvm\")\n}\nkotlin {\n    compilerOptions {\n        optIn.add(\"foo\")\n    }\n}\n";
    let (lexer, deep) = both(source);
    let lex_ev = events(&lexer);
    let deep_ev = events(&deep);
    assert!(!deep_ev.contains(r#"["m",[["n","plugins"]]]"#), "singleton merge in CST: {deep_ev}");
    assert!(!deep_ev.contains(r#"["m",[["n","kotlin"]]]"#), "singleton merge in CST: {deep_ev}");
    assert!(deep_ev.contains(r#"["x",1,["n","plugins"]]"#), "{deep_ev}");
    assert!(deep_ev.contains(r#"["x",4,["n","kotlin"]]"#), "{deep_ev}");
    assert!(deep_ev.contains(r#"["x",5,["n","compilerOptions"]]"#), "{deep_ev}");
    // Inner call must not be duplicated into line 5's statement event.
    assert_eq!(deep_ev.matches(r#"["n","optIn"]"#).count(), 1, "{deep_ev}");
    // Outer and inner calls are all preserved in CST.
    let calls = call_names(&deep);
    for want in [("kotlin", 2), ("compilerOptions", 5), ("optIn.add", 6)] {
        assert!(calls.iter().any(|(p, l)| (p.as_str(), *l) == want), "missing {want:?} in {calls:?}");
    }
    assert!(lex_ev.contains(r#"["x",1,["n","plugins"]]"#), "{lex_ev}");
    assert!(lex_ev.contains(r#"["x",5,["n","compilerOptions"]]"#), "{lex_ev}");
}

#[test]
fn standalone_trailing_lambda_statements_do_not_duplicate_inner_body() {
    let source = r#"fun configure() {
    configurations.all {
        doFirst {
            work(1)
        }
    }
    tasks.register("dist") {
        dependsOn(":core")
    }
}
"#;
    let (lexer, deep) = both(source);
    let lex_ev = events(&lexer);
    let deep_ev = events(&deep);
    assert!(deep_ev.contains(r#"["x",2,["n","configurations.all"]]"#), "{deep_ev}");
    assert!(deep_ev.contains(r#"["x",3,["n","doFirst"]]"#), "{deep_ev}");
    assert!(deep_ev.contains(r#"["x",7,["c","#), "{deep_ev}");
    // `tasks.register("dist")` event must not merge `dependsOn(":core")`.
    assert!(!deep_ev.contains(r#"["x",7,["m","#), "{deep_ev}");
    // `work` and `dependsOn` are emitted once each on their own lines.
    assert_eq!(deep_ev.matches(r#"["x",4,"#).count(), 1, "{deep_ev}");
    assert_eq!(deep_ev.matches(r#"["x",8,"#).count(), 1, "{deep_ev}");
    let calls = call_names(&deep);
    for want in [("configurations.all", 2), ("doFirst", 3), ("work", 4), ("tasks.register", 7), ("dependsOn", 8)] {
        assert!(calls.iter().any(|(p, l)| (p.as_str(), *l) == want), "missing {want:?} in {calls:?}");
    }
    assert!(lex_ev.contains(r#"["x",2,["n","configurations.all"]]"#), "{lex_ev}");
    assert!(lex_ev.contains(r#"["x",3,["n","doFirst"]]"#), "{lex_ev}");
}

#[test]
fn safe_call_let_and_value_position_lambdas_keep_body_in_value() {
    let source = r#"fun f(x: String?) {
    val y = lazy { compute(1) }
    x?.let { use(it) }
    x.let { use(it) }
}
"#;
    let (_, deep) = both(source);
    let deep_ev = events(&deep);
    // Assignment value keeps the lazy lambda body.
    assert!(deep_ev.contains(r#"["a",2,["y"],["m",[["n","lazy"],["c","#), "{deep_ev}");
    // Safe-call `?.let` and `.let` keep their lambda body in the statement event.
    assert!(deep_ev.contains(r#"["x",3,["c","#) || deep_ev.contains(r#"["x",3,["m","#), "{deep_ev}");
    assert!(deep_ev.contains(r#"["x",4,["c","#) || deep_ev.contains(r#"["x",4,["m","#), "{deep_ev}");
}
