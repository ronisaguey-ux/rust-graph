//! The four Python grammar gaps the differential fixtures recorded, one test
//! each: the CST must name what the one-pass lexer named.
//!
//! - a star import is a real node, not a comment-shaped omission;
//! - `a, b = f(x), 1` keeps its targets as list nodes a reader can name;
//! - `f"{x}"` keeps its fields, with spans over the expressions inside;
//! - `three = lambda z: z` names the binding `three`.
//!
//! Each test reads the shipped fixture, so the fixture and the assertion
//! cannot drift apart, and asserts node kinds and byte spans rather than
//! "the file parsed".

use std::fs;
use std::path::{Path, PathBuf};


use deep_grammars::deep::tree::{Node, TOKEN};
use deep_grammars::deep::{Budget, Workspace};
use deep_grammars::python::PYTHON;

struct Parsed {
    src: Vec<u8>,
    workspace: Workspace,
}

impl Parsed {
    fn node(&self, index: usize) -> Node {
        self.workspace.tree.nodes[index]
    }

    fn kind(&self, index: usize) -> &'static str {
        PYTHON.name(self.node(index).kind)
    }

    fn text(&self, index: usize) -> &str {
        let node = self.node(index);
        std::str::from_utf8(&self.src[node.start as usize..node.end as usize]).expect("utf8 fixture")
    }

    fn is_token(&self, index: usize) -> bool {
        self.node(index).flags & TOKEN != 0
    }

    /// Every node of `kind` below the root, as indices.
    fn of_kind(&self, kind: &str) -> Vec<usize> {
        (1..self.workspace.tree.nodes.len())
            .filter(|&index| !self.is_token(index) && self.kind(index) == kind)
            .collect()
    }

    /// Direct child nodes of `index`, tokens included.
    fn children(&self, index: usize) -> Vec<usize> {
        self.workspace.tree.children(index as u32).map(|child| child as usize).collect()
    }

    fn error_nodes(&self) -> usize {
        use deep_grammars::deep::syntax::ERROR;
        (0..self.workspace.tree.nodes.len())
            .filter(|&index| self.node(index).kind == ERROR || (index > 0 && self.is_token(index) && self.node(index).flags & deep_grammars::deep::tree::HAS_ERROR != 0))
            .count()
    }
}

fn parse(name: &str) -> Parsed {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/python").join(name);
    parse_path(&path)
}

fn parse_path(path: &Path) -> Parsed {
    let src = fs::read(path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    let mut workspace = Workspace::default();
    workspace.parse(&src, &PYTHON, &Budget::default()).unwrap_or_else(|_| panic!("{path:?}: too large"));
    Parsed { src, workspace }
}

/// `source`, which must parse without an error node.
#[track_caller]
fn clean(source: &str) -> Parsed {
    let src = source.as_bytes().to_vec();
    let mut workspace = Workspace::default();
    workspace.parse(&src, &PYTHON, &Budget::default()).unwrap_or_else(|_| panic!("too large"));
    let parsed = Parsed { src, workspace };
    assert_eq!(parsed.error_nodes(), 0, "{source}\n{}", parsed.workspace.tree.sexp(&PYTHON, true));
    parsed
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/python").join(name)
}

#[test]
fn a_star_import_is_a_real_node_with_a_span_over_the_star() {
    let parsed = parse("star_import.py");
    assert_eq!(parsed.error_nodes(), 0, "{}", parsed.workspace.tree.sexp(&PYTHON, true));
    let imports = parsed.of_kind("import_from_statement");
    assert_eq!(imports.len(), 2, "{}", parsed.workspace.tree.sexp(&PYTHON, true));
    let star = imports[0];
    assert_eq!((parsed.node(star).start, parsed.node(star).end), (0, 15), "the whole clause");
    // The star is a leaf the extraction can read: a direct child of the clause,
    // by text `*`, spanning the one byte at offset 14.
    let star_leaf = parsed
        .children(star)
        .into_iter()
        .find(|&child| parsed.is_token(child) && parsed.kind(child) == "*")
        .expect("a `*` child of `from m import *`");
    assert_eq!((parsed.node(star_leaf).start, parsed.node(star_leaf).end), (14, 15), "the star byte");
    // Nothing wraps it: `wildcard_import` was the node that hid the star from a
    // reader that looks at the clause's children.
    assert!(parsed.of_kind("wildcard_import").is_empty(), "the star is not one opaque wrapper");
}

#[test]
fn tuple_and_list_targets_are_named_by_their_list_nodes() {
    let parsed = parse("tuple_assignment.py");
    assert_eq!(parsed.error_nodes(), 0, "{}", parsed.workspace.tree.sexp(&PYTHON, true));
    let assignments = parsed.of_kind("assignment");
    assert_eq!(assignments.len(), 5, "three statements and `p = q = 1`'s two nodes:\n{}", parsed.workspace.tree.sexp(&PYTHON, true));

    // `a, b = f(x), 1`: the left side is a pattern list spanning `a, b`.
    let first = assignments[0];
    assert_eq!(parsed.text(first), "a, b = f(x), 1");
    let target = parsed.children(first)[0];
    assert_eq!(parsed.kind(target), "pattern_list", "{}", parsed.workspace.tree.sexp(&PYTHON, true));
    assert_eq!((parsed.node(target).start, parsed.node(target).end), (0, 4), "`a, b`");
    let names: Vec<&str> =
        parsed.children(target).into_iter().filter(|&child| parsed.is_token(child) && parsed.kind(child) == "identifier").map(|child| parsed.text(child)).collect();
    assert_eq!(names, ["a", "b"]);

    // `[c, d] = pair()`: a list target keeps the list node and both names.
    let second = assignments[1];
    let target = parsed.children(second)[0];
    assert_eq!(parsed.kind(target), "list");
    assert_eq!((parsed.node(target).start, parsed.node(target).end), (15, 21), "`[c, d]`");
    let names: Vec<&str> =
        parsed.children(target).into_iter().filter(|&child| parsed.is_token(child) && parsed.kind(child) == "identifier").map(|child| parsed.text(child)).collect();
    assert_eq!(names, ["c", "d"]);

    // `obj.attr = a` is still one named target, not a pattern list.
    let third = assignments[2];
    let target = parsed.children(third)[0];
    assert_eq!(parsed.kind(target), "attribute");
    assert_eq!(parsed.text(target), "obj.attr");

    // `p = q = 1` nests a second assignment, so both bindings are named.
    let chain = assignments.iter().copied().find(|&node| parsed.text(node) == "p = q = 1").expect("the chain");
    let inner = parsed.children(chain).into_iter().rev().find(|&child| !parsed.is_token(child)).expect("the nested assignment");
    assert_eq!(parsed.kind(inner), "assignment");
    assert_eq!(parsed.text(inner), "q = 1");
}

#[test]
fn an_assigned_lambda_exposes_the_binding_name() {
    let parsed = parse("assigned_lambda.py");
    assert_eq!(parsed.error_nodes(), 0, "{}", parsed.workspace.tree.sexp(&PYTHON, true));
    let definitions = parsed.of_kind("function_definition");
    assert_eq!(definitions.len(), 3, "two bindings and `def use`:\n{}", parsed.workspace.tree.sexp(&PYTHON, true));

    // `three = lambda z: z` is a definition whose name is the binding, and the
    // lambda keeps its parameter and body.
    let three = definitions[0];
    assert_eq!((parsed.node(three).start, parsed.node(three).end), (0, 19));
    let name = parsed
        .children(three)
        .into_iter()
        .find(|&child| parsed.is_token(child) && parsed.kind(child) == "identifier")
        .expect("the binding name");
    assert_eq!(parsed.text(name), "three");
    let lambda = parsed.of_kind("lambda").into_iter().find(|&node| node != three).or_else(|| parsed.children(three).into_iter().find(|&child| parsed.kind(child) == "lambda")).expect("a lambda body");
    assert!(parsed.text(lambda).starts_with("lambda z: z"), "{}", parsed.text(lambda));
    assert_eq!(parsed.kind(parsed.children(lambda)[0]), "lambda", "the lambda node keeps its keyword child");

    // `scale = lambda x, k=2: x * k`: the second binding is named too.
    let scale = definitions[1];
    let name = parsed
        .children(scale)
        .into_iter()
        .find(|&child| parsed.is_token(child) && parsed.kind(child) == "identifier")
        .expect("the binding name");
    assert_eq!(parsed.text(name), "scale");
}

#[test]
fn an_f_string_keeps_each_field_with_its_own_span() {
    let parsed = parse("fstring_fields.py");
    assert_eq!(parsed.error_nodes(), 0, "{}", parsed.workspace.tree.sexp(&PYTHON, true));
    let strings = parsed.of_kind("f_string");
    assert_eq!(strings.len(), 5, "`message`, `padded`, `braces`, `total`, `document`:\n{}", parsed.workspace.tree.sexp(&PYTHON, true));

    let find = |needle: &str| parsed.src.windows(needle.len()).position(|window| window == needle.as_bytes()).expect("the construct is in the fixture");

    // `message = f"hi {name}"`: the whole f-string is one node and the field is
    // a node of its own whose span is exactly `{name}`.
    let message = strings[0];
    let start = find("f\"hi {name}\"");
    assert_eq!((parsed.node(message).start, parsed.node(message).end), (start as u32, (start + 12) as u32), "the f-string's bytes");
    assert_eq!(parsed.kind(parsed.children(message)[0]), "fstring_start");
    let field = parsed.of_kind("interpolation").into_iter().find(|&node| parsed.text(node) == "{name}").expect("the `{name}` field");
    let field_start = find("{name}");
    assert_eq!((parsed.node(field).start, parsed.node(field).end), (field_start as u32, (field_start + 6) as u32), "the field's bytes");
    assert_eq!(parsed.text(field), "{name}");
    let inner = parsed.children(field);
    assert_eq!(parsed.kind(inner[0]), "fstring_field_open", "the field's own opening brace");
    assert_eq!(parsed.kind(inner[inner.len() - 1]), "fstring_field_close", "the closer that matches it");
    assert_eq!(parsed.kind(inner[1]), "identifier", "the expression is a node, not part of a span");

    // `padded = f"{name!r:>10}"`: conversion and format spec are inside the
    // field's one span, so the expression `name` is still addressable.
    let padded = parsed.of_kind("interpolation").into_iter().find(|&node| parsed.text(node).contains("!r:>10")).expect("the conversion field");
    assert_eq!(parsed.text(padded), "{name!r:>10}");

    // `total = f"{len(name)} characters"`: the field is code, so the call in
    // it is a `call` node like any other and a reader gets the argument too.
    let total = strings[3];
    let mut call = None;
    for field in parsed.of_kind("interpolation") {
        for candidate in parsed.of_kind("call") {
            let (field, inner) = (parsed.node(field), parsed.node(candidate));
            if inner.start > field.start && inner.end < field.end && parsed.text(candidate) == "len(name)" {
                call = Some(candidate);
            }
        }
    }
    let call = call.expect("the call inside the field");
    assert_eq!(parsed.text(call), "len(name)", "the callee and its argument are both in the tree");
    assert!((parsed.node(total).start..parsed.node(total).end).contains(&parsed.node(call).start));

    // `braces = f"{{literal}} {name}"`: the escaped braces stay text and only
    // the real field is an interpolation.
    let braces = strings[2];
    let fields: Vec<&str> = parsed.of_kind("interpolation").into_iter().filter(|&node| parsed.node(node).start >= parsed.node(braces).start && parsed.node(node).end <= parsed.node(braces).end).map(|node| parsed.text(node)).collect();
    assert_eq!(fields, ["{name}"], "escaped braces are text");

    // A triple-quoted f-string keeps its text across the line break and still
    // ends at its closing quotes.
    let document = strings[4];
    let span = (parsed.node(document).start, parsed.node(document).end);
    let start = find("f\"\"\"multi");
    assert_eq!(span, (start as u32, (start + 24) as u32), "the triple string's bytes");
}

#[test]
fn an_f_string_field_holds_ordinary_code() {
    // The field is code again, so every construct that nests braces, strings
    // or calls inside it is a node the grammar already knows.
    let parsed = parse("fstring_nested.py");
    assert_eq!(parsed.error_nodes(), 0, "{}", parsed.workspace.tree.sexp(&PYTHON, true));

    let text_of = |kind: &str| -> Vec<String> { parsed.of_kind(kind).into_iter().map(|node| parsed.text(node).to_string()).collect() };

    // `f"{ {'a': 1}['a'] }"`: a dict literal inside the field keeps its own
    // braces, and the field ends at the brace that matches its own.
    assert!(text_of("dictionary").iter().any(|text| text == "{'a': 1}"), "a dict literal in a field: {:?}", text_of("dictionary"));
    // `f"{f'{len(inner)}'}"`: the nested string is an f-string of its own, and
    // the outer field still closes at the right brace.
    let strings = parsed.of_kind("f_string");
    assert!(strings.len() >= 3, "an f-string inside a field is a node, not text");
    // `f"{value:{width}.{precision}f}"`: the spec is text and its two fields
    // are interpolations of the same node kind, inside the outer field.
    let spec = parsed.of_kind("interpolation").into_iter().find(|&node| parsed.text(node).starts_with("{value:")).expect("the spec field");
    let kids = parsed.children(spec);
    assert_eq!(kids.iter().filter(|&&kid| parsed.kind(kid) == "interpolation").count(), 2, "both spec fields: {}", parsed.workspace.tree.sexp(&PYTHON, true));
    assert!(kids.iter().any(|&kid| parsed.kind(kid) == "fstring_spec_text" && parsed.text(kid) == "."), "the spec keeps its own text");
    // A call written in a field is a call, arguments and all.
    let calls = text_of("call");
    for want in ["len(inner)", "map(str, items)", "sum(values)", "join"] {
        assert!(calls.iter().any(|call| call.starts_with(want) || call.contains(want)), "{want} is not a call node: {calls:?}");
    }
    // The debug form keeps the expression it prints.
    let debug = parsed.of_kind("interpolation").into_iter().find(|&node| parsed.text(node) == "{total=}").expect("the `{total=}` field");
    assert!(parsed.children(debug).iter().any(|&child| parsed.kind(child) == "identifier" && parsed.text(child) == "total"));
}

#[test]
fn the_gap_fixtures_are_the_shipped_files() {
    for name in ["star_import.py", "tuple_assignment.py", "fstring_fields.py", "fstring_nested.py", "assigned_lambda.py"] {
        assert!(fixture(name).is_file(), "{name} is a fixture, not an inline string");
    }
}

#[test]
fn python_two_statements_parse_and_their_words_stay_names() {
    let parsed = clean("print 'a', b\nexec code in names\nraise E, 'text', trace\n");
    let texts: Vec<&str> = parsed.of_kind("print_statement").into_iter().map(|index| parsed.text(index)).collect();
    assert_eq!(texts, ["print 'a', b", "exec code in names"]);
    let parsed = clean("print(a)\nprint = exec\nx = print if print in y else exec\nprint.flush\n");
    assert!(parsed.of_kind("print_statement").is_empty());
}

#[test]
fn as_binds_a_whole_conditional() {
    let parsed = clean("with a() if c else b() as x, d as y:\n    pass\nmatch p:\n    case A() | B() as q:\n        pass\n");
    let texts: Vec<&str> = parsed.of_kind("as_pattern").into_iter().map(|index| parsed.text(index)).collect();
    assert_eq!(texts, ["a() if c else b() as x", "d as y", "A() | B() as q"]);
}

#[test]
fn a_splat_takes_a_whole_expression_but_not_the_word_in() {
    let parsed = clean("f(*a or b, **c if d else e)\nfor x, *y in z:\n    pass\n");
    let text = |kind: &str| parsed.of_kind(kind).into_iter().map(|index| parsed.text(index)).collect::<Vec<_>>();
    assert_eq!(text("list_splat"), ["*a or b"]);
    assert_eq!(text("dictionary_splat"), ["**c if d else e"]);
    assert_eq!(text("list_splat_pattern"), ["*y"]);
}

#[test]
fn a_lambda_in_a_tuple_names_no_function() {
    let parsed = clean("f = lambda: 1, 2\ng = lambda: 3\nh = lambda: 4; i = 5\n");
    let texts: Vec<&str> = parsed.of_kind("function_definition").into_iter().map(|index| parsed.text(index)).collect();
    assert_eq!(texts, ["g = lambda: 3", "h = lambda: 4"]);
}

#[test]
fn pep701_multiline_and_commented_fstring_fields_parse_cleanly() {
    let parsed = clean(
        "s = f\"{1+2 = # my comment\n  }\"\n\
         t = f\"{compute(\n    a,\n    b, # arg comment\n) + 1}\"\n",
    );
    assert_eq!(parsed.of_kind("f_string").len(), 2);
    assert_eq!(parsed.of_kind("interpolation").len(), 2);
    let calls: Vec<&str> = parsed.of_kind("call").into_iter().map(|i| parsed.text(i)).collect();
    assert_eq!(calls.len(), 1);
    assert!(calls[0].starts_with("compute("));
}

#[test]
fn python2_tuple_parameters_parse_cleanly() {
    let parsed = clean(
        "def f4(two, (compound, (argument, list))): pass\n\
         def f5((compound, first), two=(1, 2)): pass\n\
         def v3(a, (b, c), *rest): return a, b, c, rest\n\
         def d31v((x)): pass\n\
         def d32v((x,)): pass\n\
         g = lambda (a, b): a + b\n",
    );
    assert_eq!(parsed.of_kind("function_definition").len(), 6);
    assert_eq!(parsed.of_kind("tuple_parameter").len(), 6);
}

#[test]
fn python2_backtick_repr_expressions_parse_cleanly() {
    let parsed = clean(
        "x = `x`\n\
         y = `1 or 2 or 3`\n\
         z = `1, 2`\n\
         w = `helper(x)`\n",
    );
    let reprs: Vec<&str> = parsed.of_kind("repr_expression").into_iter().map(|i| parsed.text(i)).collect();
    assert_eq!(reprs, ["`x`", "`1 or 2 or 3`", "`1, 2`", "`helper(x)`"]);
    let calls: Vec<&str> = parsed.of_kind("call").into_iter().map(|i| parsed.text(i)).collect();
    assert_eq!(calls, ["helper(x)"]);
}

#[test]
fn python2_unparenthesized_comprehension_iterables_and_old_lambda() {
    let parsed = clean(
        "a = [x() for x in lambda: True, lambda: False if x()]\n\
         b = [x for x in 1, 2, 3 if x > 1]\n",
    );
    assert_eq!(parsed.of_kind("for_in_clause").len(), 2);
    assert_eq!(parsed.of_kind("if_clause").len(), 2);
}
