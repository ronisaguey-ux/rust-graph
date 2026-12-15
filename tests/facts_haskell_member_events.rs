//! Haskell declaration lines the lexer files on the module symbol.
//!
//! The one-pass lexer has no class/instance/member symbols: `instance C T
//! where`, a member binding, a `deriving instance` line and a data
//! constructor line all land on the module symbol as application-shaped
//! events (`c(0;[n:C,n:T,n:where])`). The CST walk writes those lines as
//! merge values (and `augment_haskell` Pass 3 as a whole-line merge padded
//! with placeholder calls), and the guard scopes a merge to the calls it
//! contains - placeholders only - so every name on the line counted as lost
//! even though the CST read it. `augment_haskell` now also emits the line's
//! own names in call form beside the merge; these fixtures pin that the
//! guard accepts the four shapes corpus45/haskell hits most (Functor
//! Classes/Foldable1 and Data/Complex are full of them).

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
