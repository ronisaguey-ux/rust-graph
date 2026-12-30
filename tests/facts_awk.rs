//! AWK CST grammar, lexer, and fact extraction coverage.
//!
//! Pins the general AWK/GAWK syntax, lexer rules, and CST fact extraction
//! fixes that eliminate CST degradation and differential losses.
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

use pipeline::gate::deep_integration::{self, Lang};

#[test]
fn awk_cst_parses_modern_syntax_without_errors() {
    let source = r#"@include "lib.awk"
@load "ordchr"
@namespace "demo"

BEGINFILE {
    filename = FILENAME
    gsub(/.*[/]/, "", filename)
    sub(/=/, ":", filename)
    if (ERRNO != "")
        nextfile
}

function demo::helper(a, b,   i) {
    switch (a) {
    case @/fo+ba+r/:
    case /[a-z]+/:
        print "match: " a " " b > "/dev/stderr"
        break
    default:
        printf("other: %s (%d)\n", a, b) >> "out.log"
    }
    return a (b "!")
}

BEGIN {
    x = 0x1.fp+3
    y ^= 2
    z **= 3
    a[1, 2] = "ok"
    if ((1, 2) in a)
        delete a[1, 2]
    for (print 9; 0;);
    while (("cat" | getline line) > 0)
        print line
    while ((getline word < ("file" ".txt")) > 0)
        print word |& "sort"
    f = "demo::helper"
    r = @f(x, y)
    print
    n = split(str, arr, / /)
}

ENDFILE {
    close("sort")
}

END {
    getline
}
"#;
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Awk).expect("deep parse");
    assert_eq!(cst.errors, 0, "expected 0 CST parse errors on modern AWK/GAWK syntax");
}

#[test]
fn awk_cst_handles_crlf_continuations_in_strings_and_regexes() {
    let source = "BEGIN {\r\n\tprint \\\r\n\t\t\"hi\"\r\n\tif (\"foo\" ~ /fo\\\r\no/)\r\n\t\tprint \"ok\"\r\n\telse\r\n\t\tprint \"no\"\r\n}\r\n";
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Awk).expect("deep parse");
    assert_eq!(cst.errors, 0, "expected 0 CST parse errors on CRLF continuations");
}

#[test]
fn awk_lexer_and_deep_facts_agree_with_zero_losses() {
    let source = r#"function check(a, b) {
    return a b
}

BEGIN {
    argn = " argument" (ARGC > 1 ? "s" : "")
    q = (d = "x") (e = "y")
    D[0] = D[0] (D[++c] = A[i++]) "/"
    $i = substr($i, 2, len - 2)
    n = asort(b[IGNORECASE])
    printf("b[%d] = \"%s\"\n", i, b[IGNORECASE][i])
    s = sprintf("%Pf", -nan)
    t = sub(@/fo+ba+r/, "XX", target)
    f = "check"
    r = @f(a, k = 1)
    foo::bar()
}

END {
    getline
}
"#;
    let lang = langs::by_content("awk", source.as_bytes()).expect("AWK lang");
    let lex = parser::parse(source.as_bytes(), lang);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Awk).expect("deep parse");
    assert_eq!(cst.errors, 0, "expected 0 CST parse errors");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Awk);

    // Non-call `(` concatenation must not invent a call on `D` in `D[0] (...)`.
    assert!(
        !lex.symbols[0].calls.iter().any(|c| c.path == "D"),
        "unexpected bogus call D from D[0] (...): {:?}",
        lex.symbols[0].calls
    );
    // `$i = ...` stores into a field of the line, which is `$0`; `i` is read.
    assert!(
        deep.symbols[0].events.contains(r#"["a",9,["$0"],"#) && !deep.symbols[0].events.contains(r#"["a",9,["i"],"#),
        "missing $i assignment target: {}",
        deep.symbols[0].events
    );
    // Namespace call `foo::bar()` carries receiver `foo`.
    assert!(
        deep.symbols[0].events.contains(r#"["n","foo"],[]]"#),
        "missing namespace receiver on foo::bar(): {}",
        deep.symbols[0].events
    );
    // An indirect call through a known string binding resolves to the function.
    assert!(
        deep.symbols[0].calls.iter().any(|call| call.path == "check" && call.line == 15),
        "missing resolved indirect call to check at line 15: {:?}",
        deep.symbols[0].calls
    );
    assert!(
        lex.symbols[0].calls.iter().any(|call| call.path == "check" && call.line == 15),
        "lexer dropped resolved indirect call to check at line 15: {:?}",
        lex.symbols[0].calls
    );
    // Guard reports zero differential losses between lexer and CST records.
    let verdict = pipeline::loses_in(&lex, &deep, source);
    assert!(
        !verdict.lost(),
        "expected 0 losses, got {:?}: {}",
        verdict.why(),
        verdict.detail()
    );
}
