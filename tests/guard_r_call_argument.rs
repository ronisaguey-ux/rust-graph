//! R calls: the argument a call reads stays inside the call.
//!
//! The R deep reader writes a statement as a merge of the names on its line,
//! and its calls carried placeholder arguments (`[0]`). The guard scopes a
//! lexer `c:` value to the call atoms of a deep merge, so `as.matrix(x)` -
//! `c(0;[n:x])` to the lexer - read as a lost `x` when the CST's call had
//! no argument. The LAPACK header below is the shortest source that loses it.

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

fn lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("r", source.as_bytes()).expect("an R row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::R).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::R)
}

fn all_events(facts: &Facts) -> String {
    let mut out = String::new();
    for symbol in &facts.symbols {
        out.push_str(&symbol.events);
    }
    out
}

#[test]
fn an_r_call_argument_is_inside_the_cst_call() {
    let source = concat!(
        "La.svd <- function(x, nu = min(n, p), nv = min(n, p))\n",
        "{\n",
        "    if(!is.logical(x) && !is.numeric(x) && !is.complex(x))\n",
        "\tstop(\"argument to 'La.svd' must be numeric or complex\")\n",
        "    if (any(!is.finite(x))) stop(\"infinite or missing values in 'x'\")\n",
        "    x <- as.matrix(x)\n",
        "    n <- nrow(x)\n",
        "    p <- ncol(x)\n",
        "    if(!n || !p) stop(\"a dimension is zero\")\n",
        "    zero <- if(is.complex(x)) 0+0i else 0\n",
        "}\n",
    );
    let lexer = lexer_facts(source);
    let deep = deep_facts(source);

    // Preconditions, in the readers' own event JSON: the lexer files the call
    // as a call, the CST files the line as a merge.
    assert!(all_events(&lexer).contains(r#"["c","#), "lexer call: {}", all_events(&lexer));
    assert!(all_events(&deep).contains(r#"["m",["#), "deep merge: {}", all_events(&deep));
    // The pinned construct: the call that reads `x` carries it as an argument.
    assert!(
        all_events(&deep).contains(r#"[0,["n","x"]]"#),
        "the call around x: {}",
        all_events(&deep)
    );

    let verdict = pipeline::loses(&lexer, &deep);
    assert!(!verdict.lost(), "the argument name is inside the call: {verdict:?}");
}
