//! Coroner's fact extensions: what the CST reader counts for a function.
//!
//! Each field is asserted on a small source written for it, so a heuristic
//! change fails the metric it changed rather than a golden blob. Everything is
//! gated by `coroner-facts`; the default build has no such test compiled.

#![cfg(all(feature = "coroner-facts", feature = "deep"))]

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
#[path = "../src/deep/mod.rs"]
mod deep;
#[path = "../src/deep_integration.rs"]
mod deep_integration;
#[path = "../src/deep_facts/mod.rs"]
mod deep_facts;

use deep_integration::Lang;
use facts::Facts;

fn extract(source: &str, lang: Lang) -> Facts {
    let tree = deep_integration::parse_file(source.as_bytes(), lang).expect("the source parses");
    deep_facts::extract(source.as_bytes(), &tree, lang)
}

fn coroner<'a>(facts: &'a Facts, name: &str) -> &'a facts::CoronerSymbol {
    let index = facts.symbols.iter().position(|symbol| symbol.name == name).expect("a symbol with that name");
    facts.coroner.as_ref().expect("coroner facts for the file").symbol(index).expect("coroner facts for the symbol")
}

fn structure<'a>(facts: &'a Facts, name: &str) -> &'a facts::StructureMetrics {
    &coroner(facts, name).structure
}

#[test]
fn structure_metrics_read_a_python_function() {
    let source = r#"def wrapper(a, b):
    return target(a, b)

def not_wrapper(x):
    return x + 1

def branches(items, flag=False, opts={}, seen=[]):
    total = 0
    for item in items:
        if item and flag:
            total += item
        elif item or flag:
            total -= 1
    try:
        risky()
    except ValueError:
        pass
    except KeyError:
        pass
    return total
"#;
    let facts = extract(source, Lang::Python);

    let wrapper = structure(&facts, "wrapper");
    assert_eq!(wrapper.param_count, 2);
    assert!(wrapper.is_forwarding_wrapper, "wrapper forwards (a, b)");
    assert_eq!(wrapper.branch_count, 0);
    assert_eq!(wrapper.loc, 2);

    let not_wrapper = structure(&facts, "not_wrapper");
    assert!(!not_wrapper.is_forwarding_wrapper, "x + 1 is not forwarding");

    let branches = structure(&facts, "branches");
    assert_eq!(branches.param_count, 4);
    assert_eq!(branches.mutable_default_params, vec!["opts".to_string(), "seen".to_string()]);
    assert!(!branches.is_forwarding_wrapper);
    assert_eq!(branches.empty_catch_spans.len(), 2, "two bare excepts");
    assert!(branches.branch_count >= 5, "for, if, and, elif, or: {}", branches.branch_count);
    assert!(branches.max_nesting_depth >= 2);
}

#[test]
fn structure_metrics_read_a_javascript_function() {
    let source = "function wrap(a, b) {\n  return inner(a, b);\n}\nfunction branchy(x) {\n  if (x && x > 1) { return 1; }\n  for (let i = 0; i < x; i++) { x--; }\n  return 0;\n}\n";
    let facts = extract(source, Lang::JavaScript);
    let wrap = structure(&facts, "wrap");
    assert!(wrap.is_forwarding_wrapper, "inner(a, b) forwards the parameters");
    assert_eq!(wrap.param_count, 2);
    let branchy = structure(&facts, "branchy");
    assert!(!branchy.is_forwarding_wrapper);
    assert!(branchy.branch_count >= 3, "if, &&, for: {}", branchy.branch_count);
}

#[test]
fn a_one_line_file_never_indexes_a_missing_parent() {
    // Every construct shares the span (1, 1), so matching by span alone once
    // handed a call node to a function symbol and the scope walk read the
    // parent of the root. The matcher prefers definitions; the walk never
    // indexes a sentinel.
    let source = "(function () { return 1; })(); function b() { return 2; }\n";
    let facts = extract(source, Lang::JavaScript);
    let b = coroner(&facts, "b");
    assert!(b.structure.loc > 0);
    assert!(b.cst.node_count > 0);
}

#[test]
fn comment_metrics_count_lines_and_overlap() {
    let source = "def f():\n    # add total to the accumulator\n    total = 0  # start\n    return total\n";
    let facts = extract(source, Lang::Python);
    let file = facts.coroner.as_ref().expect("file metrics").comments.clone();
    assert_eq!(file.comment_lines, 1, "one comment-only line");
    assert_eq!(file.code_lines, 3, "def, the assignment and the return");
    assert!(file.identifier_overlap > 0.0, "total is in the comment and the code");
    let function = coroner(&facts, "f").comments.clone();
    assert_eq!(function.comment_lines, 1);
    assert_eq!(function.code_lines, 3);
}

#[test]
fn resource_events_follow_source_order() {
    let source = r#"def io(path):
    with open(path) as fh:
        data = fh.read()
    lock.acquire()
    lock.release()
    return data
"#;
    let facts = extract(source, Lang::Python);
    let events: Vec<(String, String, bool)> = coroner(&facts, "io")
        .resources
        .iter()
        .map(|event| (event.kind().to_string(), event.name.clone(), event.scoped))
        .collect();
    assert_eq!(events.first(), Some(&("open".to_string(), "with".to_string(), true)), "{events:?}");
    assert!(events.contains(&("open".to_string(), "open".to_string(), false)), "{events:?}");
    assert!(events.contains(&("lock".to_string(), "acquire".to_string(), false)), "{events:?}");
    assert!(events.contains(&("unlock".to_string(), "release".to_string(), false)), "{events:?}");
}

#[test]
fn scope_refs_bind_write_read_and_discard() {
    let source = r#"def f(arg):
    total = 0
    for item in arg:
        total += item
    helper()
    return total
"#;
    let facts = extract(source, Lang::Python);
    let scopes = &coroner(&facts, "f").scopes;
    assert!(scopes.bindings.iter().any(|binding| binding.name == "arg" && binding.kind == facts::BINDING_PARAM));
    assert!(scopes.bindings.iter().any(|binding| binding.name == "item"), "the loop variable binds");
    assert_eq!(scopes.writes.iter().find(|(name, _)| name == "total").map(|(_, count)| *count), Some(2), "assign and +=");
    assert_eq!(scopes.reads.iter().find(|(name, _)| name == "total").map(|(_, count)| *count), Some(1), "the return");
    assert_eq!(scopes.discarded_calls.len(), 1, "helper() drops its value");
}

#[test]
fn a_name_expression_is_a_reference() {
    // A member call, a bare callee and a member value are all name
    // expressions. The leaves that spell them were skipped as field names or
    // callees, so a symbol used only this way looked unused.
    let cases = [
        (Lang::Swift, "class C {\n    func run(owner: C) {\n        owner.member()\n        helper()\n        let value = owner.property\n        print(value)\n    }\n}\n"),
        (Lang::JavaScript, "function run(owner) {\n  owner.member();\n  helper();\n  let value = owner.property;\n  print(value);\n}\n"),
        (Lang::Dart, "void run(C owner) {\n  owner.member();\n  helper();\n  var value = owner.property;\n  print(value);\n}\n"),
    ];
    let mut missing = Vec::new();
    for (lang, source) in cases {
        let facts = extract(source, lang);
        let scopes = &coroner(&facts, "run").scopes;
        for name in ["owner", "member", "helper", "property"] {
            if !scopes.reads.iter().any(|(read, _)| read == name) {
                missing.push(format!("{lang:?}: {name} (reads {:?})", scopes.reads));
            }
        }
    }
    assert!(missing.is_empty(), "name expressions are references:\n{}", missing.join("\n"));
}

#[test]
fn cfg_blocks_span_what_a_terminator_strands() {
    let source = r#"def f(x):
    if x:
        return 1
        dead()
    while false:
        body_call()
    return 2
"#;
    let facts = extract(source, Lang::Python);
    let cfg = &coroner(&facts, "f").cfg;
    assert_eq!(cfg.terminators, vec!["return".to_string(), "return".to_string()]);
    assert!(cfg.unreachable_spans.iter().any(|(first, _, _, _)| *first == 4), "dead() is line 4: {:?}", cfg.unreachable_spans);
    assert_eq!(cfg.literal_folds.len(), 1, "while false: {:?}", cfg.literal_folds);
}

#[test]
fn normalized_cst_hash_ignores_names_and_values_but_not_shape() {
    let a = extract("def f(x):\n    return x + 1\n", Lang::Python);
    let b = extract("def g(y):\n    return y + 2\n", Lang::Python);
    let c = extract("def f(x):\n    return x - 1\n", Lang::Python);
    assert_eq!(coroner(&a, "f").cst.hash, coroner(&b, "g").cst.hash, "names and numbers normalize");
    assert_ne!(coroner(&a, "f").cst.hash, coroner(&c, "f").cst.hash, "+ and - are different shapes");
    assert!(coroner(&a, "f").cst.node_count > 0);
}
