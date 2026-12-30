//! Tcl comments inside braced words must not swallow the closing brace.
//!
//! A Tcl `#` only starts a comment at command start, and a braced word's
//! contents are literal until the `}` that closes it. The shared lexer used
//! to skip every `#` to the end of the line, so `[namespace code {f ;#}]`
//! lost both `}` and `]`, left the bracket open, and folded the rest of
//! `tcltest.tcl` into one statement that overflowed the parser stack.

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

#[allow(unused_imports)]
use pipeline::gate::*;

use deep_integration::Lang;

fn no_loss(source: &str) {
    let language = langs::by_content("tcl", source.as_bytes()).expect("a Tcl row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Tcl).expect("a Tcl tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Tcl);
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "{source}\n{}", verdict.detail());
}

fn op_tokens(source: &str) -> Vec<Vec<u8>> {
    let language = langs::by_content("tcl", source.as_bytes()).expect("a Tcl row");
    let mut lexer = lexer::Lexer::new(source.as_bytes(), language);
    let mut ops = Vec::new();
    loop {
        let token = lexer.next();
        if token.kind == lexer::Kind::Eof {
            return ops;
        }
        if token.kind == lexer::Kind::Op {
            ops.push(source.as_bytes()[token.start as usize..token.end as usize].to_vec());
        }
    }
}

#[test]
fn comment_inside_braced_word_keeps_closing_brace_and_bracket() {
    let src = "set x [namespace code {SetSelectedConstraints ;#}]\n";
    let ops = op_tokens(src);
    assert_eq!(ops.iter().filter(|op| op.as_slice() == b"}").count(), 1, "ops: {ops:?}");
    assert_eq!(ops.iter().filter(|op| op.as_slice() == b"]").count(), 1, "ops: {ops:?}");
}

#[test]
fn balanced_braces_in_a_comment_do_not_end_the_word_early() {
    let src = "proc p {} {\n    # prose with { braces } in it\n    set x 1\n}\nproc q {} {\n    set y 2\n}\n";
    let ops = op_tokens(src);
    let open = ops.iter().filter(|op| op.as_slice() == b"{").count();
    let close = ops.iter().filter(|op| op.as_slice() == b"}").count();
    assert_eq!(open, close, "ops: {ops:?}");
    no_loss(src);
}

#[test]
fn tcltest_trace_then_proc_does_not_fold() {
    let src = "proc Before {} {\n    set x 1\n}\ntrace add variable Option(-constraints) write \\\n        [namespace code {SetSelectedConstraints ;#}]\nproc After {} {\n    set y 2\n}\n";
    no_loss(src);
    let language = langs::by_content("tcl", src.as_bytes()).expect("a Tcl row");
    let facts = parser::parse(src.as_bytes(), language);
    assert!(
        facts.symbols.iter().any(|s| s.name == "After" && s.line == 6),
        "missing proc After on line 6: {:?}",
        facts.symbols.iter().map(|s| (&s.name, s.line)).collect::<Vec<_>>()
    );
}

#[test]
fn hash_inside_braced_regexp_argument_is_not_a_comment_to_line_end() {
    let src = "proc f {line} {\n    if {[regexp {#} $line]} {return}\n    puts ok\n}\n";
    let ops = op_tokens(src);
    let open = ops.iter().filter(|op| op.as_slice() == b"{").count();
    let close = ops.iter().filter(|op| op.as_slice() == b"}").count();
    assert_eq!(open, close, "ops: {ops:?}");
    no_loss(src);
}
