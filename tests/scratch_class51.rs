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

#[test]
fn dump_class51() {
    let path = std::env::var("SCRATCH_FILE").unwrap_or_else(|_| {
        "/tmp/opencode/lean/corpus45-large/javascript/45fad83e-edit.js".to_string()
    });
    // The dump reads a file of one machine; without it there is nothing to show.
    let Ok(source) = std::fs::read_to_string(&path) else {
        eprintln!("skipped: no file at {path} (set SCRATCH_FILE)");
        return;
    };
    let language = langs::by_content("js", source.as_bytes()).expect("a JavaScript row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::JavaScript).expect("tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::JavaScript);
    let verdict = pipeline::loses_in(&lexer, &deep, &source);
    eprintln!("VERDICT lost={} why={:?} detail={}", verdict.lost(), verdict.why(), verdict.detail());
    {
        let lang = Lang::JavaScript.language();
        let line_of = |off: u32| -> usize {
            1 + source.as_bytes()[..off as usize].iter().filter(|&&b| b == b'\n').count()
        };
        for node in cst.nodes.iter() {
            if node.kind == 0 { continue; }
            let ln = line_of(node.start);
            if (1455..=1470).contains(&ln) {
                eprintln!("NODE line {} kind {}", ln, lang.name(node.kind));
            }
        }
    }
    if let Ok(filter) = std::env::var("SCRATCH_LINE") {
        let line: u32 = filter.parse().unwrap();
        let lo = line.saturating_sub(3);
        for s in &deep.symbols {
            if s.line >= lo && s.line <= line + 3 {
                eprintln!("DEEP sym {:?} line={} events={}", s.name, s.line, s.events);
            }
        }
        for s in &lexer.symbols {
            if s.line >= lo && s.line <= line + 3 {
                eprintln!("LEX  sym {:?} line={} events={}", s.name, s.line, s.events);
            }
        }
    } else {
        for s in &deep.symbols {
            if s.events.contains("c(0;[0])") || s.events.contains("\"c\"") {
                eprintln!("DEEP sym {:?} line={} events={}", s.name, s.line, s.events);
            }
        }
    }
}
