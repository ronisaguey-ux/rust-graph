//! Headers and members of classes, instances and types, from both readers.
//!
//! None of these lines is an expression, and an application inside a member
//! belongs to the member. The guard compares the two records: a line that only
//! one reader takes for a call shows up as a loss.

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
    let language = langs::by_content("hs", source.as_bytes()).expect("a Haskell row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Haskell).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Haskell)
}

fn assert_no_loss(source: &str) {
    let verdict = pipeline::loses_in(&lexer_facts(source), &deep_facts(source), source);
    assert!(!verdict.lost(), "the CST lost a fact on this line shape: {verdict:?}\n{source}");
}

#[test]
fn haskell_instance_header_and_member_line_are_covered() {
    assert_no_loss("module InstancePlain where\n\ndata T = T\n\ninstance C T where\n    m = bar\n");
}

#[test]
fn haskell_deriving_instance_line_is_covered() {
    assert_no_loss("module DerivingInst where\n\ndata T = T\n\nderiving instance Show T\n");
}

#[test]
fn haskell_data_and_pattern_lines_are_covered() {
    assert_no_loss("module PatternSyn where\n\ndata P = MkP Int\n\npattern P x = MkP x\n");
}

#[test]
fn haskell_nested_application_member_line_is_covered() {
    assert_no_loss("module M where\n\nclass C a where\n    liftX :: (Int -> a -> String) -> [a] -> String\n    liftX sp sl = showListWith (liftShowsPrec sp sl 0)\n");
}

#[test]
fn haskell_gadt_header_and_constructor_lines_are_covered() {
    assert_no_loss("module Gadt where\n\ndata T a where\n    MkT :: Int -> T Int\n");
}
