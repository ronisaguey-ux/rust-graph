//! In Rust `this` is an ordinary name, not the receiver.
//!
//! serde_derive's de.rs and ser.rs call `this::this_type(cont)` on a module
//! named `this`. The lexer rewrote the word `this` to `self` (right for
//! JS, Java, C#, wrong for Rust), so its value was `c(n:self;[n:cont])`
//! while the CST wrote `c(n:this;[n:cont])`, and the file fell back.
//!
//! What is pinned is that both readers write `this` and neither writes `self`.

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
        out.push_str(&symbol.name);
        out.push(' ');
        out.push_str(&symbol.events);
        out.push('\n');
    }
    out
}

fn both(source: &str) -> (String, String) {
    let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
    let lexer = parser::parse(source.as_bytes(), language);
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a Rust tree");
    let deep = deep_facts::extract(source.as_bytes(), &cst, Lang::Rust);
    (events(&lexer), events(&deep))
}

const SRC: &str = "mod this;\n\nfn new(cont: &Container) -> u32 {\n    let this_type = this::this_type(cont);\n    this_type\n}\n";

#[test]
fn rust_this_is_a_name_not_the_receiver() {
    let (lexer, deep) = both(SRC);
    assert!(deep.contains("\"this\""), "the cst did not write `this`: {deep}");
    assert!(lexer.contains("\"this\""), "the lexer did not write `this`: {lexer}");
    assert!(!lexer.contains("\"self\""), "the lexer read `this` as the receiver: {lexer}");
}

// `let mut this = self.project(); *this.is_terminated`: a field access on a
// binding is written as the receiver by the CST (`self.is_terminated`), so
// the lexer keeps writing it that way; only a `this::` path keeps the word.
const FIELD: &str = "impl F for X {\n    fn poll(self: Pin<&mut Self>) {\n        let mut this = self.project();\n        if *this.is_terminated {\n            return;\n        }\n    }\n}\n";

#[test]
fn rust_this_field_access_stays_the_receiver() {
    let (lexer, deep) = both(FIELD);
    assert!(deep.contains("self.is_terminated"), "the cst no longer writes the receiver: {deep}");
    assert!(lexer.contains("self.is_terminated"), "the lexer wrote the binding, not the receiver: {lexer}");
}

// `unsafe fn base_ptr(this: *const Self)` then `(*this).base`: a parameter
// named `this` keeps its name in the CST, so the lexer must not turn it into
// the receiver.
const PARAM: &str = "struct S;\nimpl S {\n    unsafe fn base_ptr(this: *const Self) -> *const u8 {\n        unsafe { &raw const (*this).base }\n    }\n}\n";

#[test]
fn rust_this_parameter_is_a_name() {
    let (lexer, _deep) = both(PARAM);
    assert!(!lexer.contains("\"self\""), "the lexer read the parameter `this` as the receiver: {lexer}");
}
