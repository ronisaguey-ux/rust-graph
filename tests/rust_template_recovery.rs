//! Facts a Rust template still carries.
//!
//! `src/skeleton/generated.rs` in 0x2a-42_lelwel is a code-generation template:
//! its doubled braces (`impl CstData {{`) are not Rust, so the grammar recovers
//! with one `ERROR` node over the impl and the structured walk never sees the
//! `let` lines inside it. The one-pass lexer does see them, and the guard is
//! right to call the difference a loss. These two rows pin the two sides:
//! the extractor recovers a `let` binding from the flat tokens of an error
//! region, and a subscript assignment does not retype its container.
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

use facts::Facts;
use pipeline::gate::*;

use deep_integration::Lang;

fn lexer_facts(source: &str) -> Facts {
    let language = langs::by_content("rs", source.as_bytes()).expect("a Rust row");
    parser::parse(source.as_bytes(), language)
}

fn deep_facts(source: &str) -> Facts {
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a deep parse");
    deep_facts::extract(source.as_bytes(), &cst, Lang::Rust)
}

/// A trimmed copy of `CstData::open` from the lelwel template, doubled braces
/// and all. It is the shape that puts the `let` inside an error region.
const TEMPLATE_OPEN: &str = "\
struct MarkOpened(usize);
struct Node;
struct CstData { nodes: Vec<Node> }
impl CstData {{
    fn new(nodes: Vec<Node>) -> Self {{
        Self {{
            nodes,
        }}
    }}
    fn open(&mut self) -> MarkOpened {{
        let mark = MarkOpened(self.nodes.len());
        self.nodes.push(Node);
        mark
    }}
}}
";

#[test]
fn a_let_inside_a_template_error_region_is_recovered() {
    let source = TEMPLATE_OPEN;
    let lexer = lexer_facts(source);
    let deep = deep_facts(source);
    assert!(
        lexer.vars.iter().any(|(name, class)| name == "mark" && class == "MarkOpened"),
        "the lexer reads the binding: {:?}",
        lexer.vars
    );
    // The pin: the let must sit inside an ERROR node, so the structured walk
    // cannot have read it and only the token recovery can. Without this the
    // fixture could start parsing cleanly after a grammar change and the test
    // would pass for the wrong reason.
    let let_at = source.find("let mark").expect("the let line");
    let cst = deep_integration::parse_file(source.as_bytes(), Lang::Rust).expect("a deep parse");
    assert!(
        cst.nodes
            .iter()
            .any(|node| node.flags & deep_integration::FLAG_ERROR != 0
                && (node.start as usize) <= let_at
                && let_at < node.end as usize),
        "the template no longer strands the let in an ERROR node"
    );
    let verdict = pipeline::loses_in(&lexer, &deep, source);
    assert!(!verdict.lost(), "the error region hides a real binding: {}", verdict.detail());
}

#[test]
fn an_element_assignment_does_not_retype_its_container() {
    // `self.nodes[mark.0] = Node::Rule(..)`: the rule goes into the vec, and
    // `self.nodes` is still a `Vec<Node>`. `target_path` names the receiver
    // for a subscript target, so a class noted on it would be a class the
    // source does not state.
    let source = "\
enum Node { Rule(Rule) }
struct Rule;
struct CstData { nodes: Vec<Node> }
impl CstData {
    fn close(&mut self) {
        self.nodes[0] = Node::Rule(Rule);
    }
}
";
    let lexer = lexer_facts(source);
    assert!(
        !lexer.vars.iter().any(|(name, class)| name == "self.nodes" && class == "Rule"),
        "a subscript assignment retyped its container: {:?}",
        lexer.vars
    );
    let verdict = pipeline::loses_in(&lexer, &deep_facts(source), source);
    assert!(!verdict.lost(), "{}", verdict.detail());
}
