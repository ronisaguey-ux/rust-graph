//! A member call is one call, named the way the source writes it.
//!
//! `redis.eval("return 1", 1, key, owner)` used to reach the facts as two calls:
//! `redis.eval` and a bare `eval`. The bare name was an artefact of a binding
//! heuristic (push the last one or two dots' segments as extra candidates), and
//! every downstream reader treats what it finds in `calls` as a call the source
//! makes: a sink table read the `eval` as JavaScript `eval()` over request data
//! (a false CODE finding on worldcoin/developer-portal's Redis lock helper) and
//! the resolver bound `store.get(k)` to an unrelated imported `get`, fabricating
//! an EXTRACTED edge. The same pattern lived in the C augmenter (`s->get(k)`
//! also emitted `get`).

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

fn calls_of(source: &str, suffix: &str, language: Lang) -> Vec<String> {
    let cst = deep_integration::parse_file(source.as_bytes(), language).expect("a tree");
    let extracted = deep_facts::extract(source.as_bytes(), &cst, language);
    let mut out = Vec::new();
    for symbol in &extracted.symbols {
        for call in &symbol.calls {
            out.push(call.path.clone());
        }
    }
    out.retain(|path| path.contains(suffix));
    out
}

#[test]
fn a_dotted_call_does_not_also_appear_as_its_last_segment() {
    let source = "export async function lock(redis: any, key: string, owner: string) {\n  return redis.eval(\"return 1\", 1, key, owner);\n}\n";
    let calls = calls_of(source, "eval", Lang::TypeScript);
    assert!(calls.iter().any(|path| path == "redis.eval"), "the call as written is missing: {calls:?}");
    assert!(!calls.iter().any(|path| path == "eval"), "a bare `eval` the source never writes: {calls:?}");
}

#[test]
fn a_member_chain_does_not_also_appear_as_trailing_segments() {
    let source = "export function read(req: any, k: string) {\n  return req.nextUrl.searchParams.get(k);\n}\n";
    let calls = calls_of(source, "get", Lang::TypeScript);
    assert!(calls.iter().any(|path| path == "req.nextUrl.searchParams.get"), "the chain is missing: {calls:?}");
    assert!(!calls.iter().any(|path| path == "searchParams.get"), "an invented suffix call: {calls:?}");
    assert!(!calls.iter().any(|path| path == "get"), "an invented bare call: {calls:?}");
}

#[test]
fn an_arrowed_c_member_call_does_not_also_appear_as_its_last_segment() {
    let source = "void run(struct store *s, char *k) {\n  s->get(k);\n}\n";
    let calls = calls_of(source, "get", Lang::C);
    assert!(calls.iter().any(|path| path == "s.get"), "the call as written is missing: {calls:?}");
    assert!(!calls.iter().any(|path| path == "get"), "a bare `get` the source never writes: {calls:?}");
}
