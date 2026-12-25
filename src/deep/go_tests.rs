//! Tests of the Go grammar on the runtime `rust-graph` compiles: exact trees,
//! malformed input, depth and mutation. The grammar is `deep-grammars`'
//! `batch_a/go.rs`, whose own tests read its fixtures.

use super::budget::Budget;
use super::go::*;
use super::parser::Workspace;
use super::tests::{check, mutate, on_big_stack, Rng};
use super::tree::HAS_ERROR;

fn parse(src: &str) -> Workspace {
    let mut workspace = Workspace::default();
    let outcome = workspace.parse(src.as_bytes(), &GO, &Budget::default()).unwrap();
    assert!(outcome.complete(), "{src:?}: {}", outcome.describe());
    check(&workspace, src.as_bytes(), &GO);
    workspace
}

fn named(src: &str) -> String {
    parse(src).tree.sexp(&GO, true)
}

fn clean(src: &str) -> bool {
    parse(src).tree.root().flags & HAS_ERROR == 0
}

/// The expression in `var _ = SRC`.
fn expression(src: &str) -> String {
    let tree = named(&format!("package p\nvar _ = {src}\n"));
    let prefix = "(source_file (package_clause package identifier) (var_declaration var (var_spec identifier ";
    tree.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(")))")).unwrap_or_else(|| panic!("{src}: {tree}")).to_string()
}

#[test]
fn an_error_stays_inside_its_construct() {
    // A missing value is an error inside its statement; the next statement
    // and the next function survive whole.
    assert_eq!(
        named("package p\nfunc f() { x := ; y() }\nfunc g() {}\n"),
        "(source_file (package_clause package identifier) (function_declaration func identifier (parameter_list) (block (short_var_declaration identifier (ERROR MISSING)) (call_expression identifier (arguments)))) (function_declaration func identifier (parameter_list) (block)))"
    );
    // An unclosed parenthesis costs its own `if`, not the next function.
    let tree = named("package p\nfunc f() { if (x { y() } }\nfunc g() {}\n");
    assert!(tree.contains("(parenthesized_expression UNCLOSED"), "{tree}");
    assert!(tree.ends_with("(function_declaration func identifier (parameter_list) (block)))"), "{tree}");
    // A bad token inside an argument list stays in that list.
    assert_eq!(
        named("package p\nvar x = f(1, $, 2)\nvar y = 2\n"),
        "(source_file (package_clause package identifier) (var_declaration var (var_spec identifier (call_expression identifier (arguments int_literal (ERROR UNKNOWN) int_literal)))) (var_declaration var (var_spec identifier int_literal)))"
    );
}

#[test]
fn operators_nest_by_precedence() {
    let cases = [
        ("a + b * c", "(binary_expression identifier (binary_expression identifier identifier))"),
        ("a * b + c", "(binary_expression (binary_expression identifier identifier) identifier)"),
        ("a || b && c == d", "(binary_expression identifier (binary_expression identifier (binary_expression identifier identifier)))"),
        ("a << 1 | b", "(binary_expression (binary_expression identifier int_literal) identifier)"),
        ("a &^ b", "(binary_expression identifier identifier)"),
        ("-x.y", "(unary_expression (selector_expression identifier identifier))"),
        ("*p.f()", "(unary_expression (call_expression (selector_expression identifier identifier) (arguments)))"),
        ("<-ch", "(unary_expression identifier)"),
        ("x.(T).m", "(selector_expression (type_assertion_expression identifier (asserted_type identifier)) identifier)"),
        ("f[int](x)", "(call_expression (index_expression identifier (index identifier)) (arguments identifier))"),
        ("s[a:b:c]", "(index_expression identifier (index identifier identifier identifier))"),
        ("T{1, k: v}", "(composite_literal identifier (literal_value int_literal (keyed_element identifier identifier)))"),
        ("&T{}", "(unary_expression (composite_literal identifier (literal_value)))"),
        ("func(x int) int { return x }(1)", "(call_expression (func_literal func (parameter_list (parameter_declaration identifier identifier)) identifier (block (return_statement return identifier))) (arguments int_literal))"),
        ("[]int{1}[0]", "(index_expression (composite_literal (array_type (array_length) identifier) (literal_value int_literal)) (index int_literal))"),
        ("map[string]int{\"a\": 1}", "(composite_literal (map_type map (map_key identifier) identifier) (literal_value (keyed_element interpreted_string_literal int_literal)))"),
    ];
    for (src, want) in cases {
        assert_eq!(expression(src), want, "{src:?}");
    }
}

#[test]
fn declarations_types_and_generics() {
    let tree = named("package p\ntype Pair[K comparable, V any] struct {\n\tKey K\n\tbuf [64]byte `json:\"b\"`\n\tsync.Mutex\n}\ntype A [N]int\n");
    assert!(tree.contains("(type_spec identifier (type_parameter_list (type_parameter_declaration identifier identifier) (type_parameter_declaration identifier identifier)) (struct_type struct (field_declaration_list (field_declaration identifier identifier) (field_declaration identifier (array_type (array_length int_literal) identifier) raw_string_literal) (field_declaration (qualified_type identifier identifier)))))"), "{tree}");
    assert!(tree.contains("(type_spec identifier (array_type (array_length identifier) identifier))"), "`type A [N]int` is an array: {tree}");
    // `a, b int`: the first name reads as a type, the second as a parameter.
    let tree = named("package p\nfunc (p *Pair[K, V]) Get(a, b int, rest ...string) (int, error)\n");
    assert!(tree.contains("(method_declaration func (parameter_list (parameter_declaration identifier (pointer_type (generic_type identifier (type_arguments identifier identifier))))) identifier (parameter_list identifier (parameter_declaration identifier identifier) (parameter_declaration identifier identifier)) (parameter_list identifier identifier))"), "{tree}");
    assert!(clean("package p\nimport (\n\t\"fmt\"\n\tstr \"strings\"\n\t. \"math\"\n)\nconst (\n\tA = iota\n\tB\n)\nvar x, y int = 1, 2\ntype (\n\tF func(int) (string, error)\n\tC <-chan map[string][]*T\n\tI interface {\n\t\t~int | ~string\n\t\tio.Reader\n\t\tM(x int) bool\n\t}\n\tAlias = int\n)\nfunc G[T any, S ~[]T](s S) T { var z T; return z }\n"));
}

#[test]
fn statements_and_headers() {
    let tree = named("package p\nfunc f() {\n\tfor i := 0; i < n; i++ {\n\t}\n\tfor _, x := range []int{1, 2} {\n\t\tx++\n\t}\n\tif want := []string{\"x\"}; !eq(got, want) {\n\t}\n}\n");
    assert!(tree.contains("(for_clause (short_var_declaration identifier int_literal) (binary_expression identifier identifier) (inc_statement identifier))"), "{tree}");
    assert!(tree.contains("(range_clause identifier identifier range (composite_literal (array_type (array_length) identifier) (literal_value int_literal int_literal))) (block (inc_statement identifier))"), "{tree}");
    assert!(tree.contains("(if_statement if (short_var_declaration identifier (composite_literal (array_type (array_length) identifier) (literal_value interpreted_string_literal))) (unary_expression (call_expression identifier (arguments identifier identifier))) (block))"), "{tree}");
    // After a name, a header's `{` is the body.
    assert!(named("package p\nfunc f() { for x {\n} }\n").contains("(for_statement for identifier (block))"));
    assert!(clean("package p\nfunc f() {\n\tswitch t := v.(type) {\n\tcase int, []string:\n\t\tfallthrough\n\tdefault:\n\t}\n\tselect {\n\tcase v, ok := <-ch:\n\t\t_ = v\n\tcase ch <- 1:\n\tdefault:\n\t}\nL:\n\tfor {\n\t\tbreak L\n\t}\n\tgo func() { defer wg.Done() }()\n\tx, y = y, x\n\tm[k] += 1\n\tgoto L\n}\n"));
}

#[test]
fn line_breaks_insert_semicolons() {
    // After an operand a line break ends the statement; after an operator it does not.
    assert_eq!(
        named("package p\nfunc f() {\n\tx := a +\n\t\tb\n\treturn\n}\n"),
        "(source_file (package_clause package identifier) (function_declaration func identifier (parameter_list) (block (short_var_declaration identifier (binary_expression identifier identifier)) (return_statement return))))"
    );
    // `x` then `++y` on the next line: two statements, and the second is an error.
    assert!(!clean("package p\nfunc f() {\n\tx\n\t++y\n}\n"));
    // A general comment with a line break counts as one.
    assert!(clean("package p\nvar a = 1 /* one\n*/ var b = 2\n"));
    let workspace = parse("package p\nvar s = `raw\nstring` + \"\\\"\" + 'x'\nvar n = 0x1F_ff + 1e3 + .5i + 0o17 + 0b1\n");
    let kinds: Vec<&str> = (0..workspace.tokens.len()).filter(|&at| !GO.is_trivia(workspace.tokens.kind[at])).map(|at| GO.name(workspace.tokens.kind[at])).collect();
    assert_eq!(
        kinds,
        [
            "package", "identifier", ";", "var", "identifier", "=", "raw_string_literal", "+", "interpreted_string_literal", "+", "rune_literal", ";", "var", "identifier", "=", "int_literal", "+",
            "float_literal", "+", "imaginary_literal", "+", "int_literal", "+", "int_literal", ";"
        ]
    );
}

/// Malformed inputs: each must report an error, and keep its root.
#[test]
fn malformed_inputs_report_errors() {
    let bad = [
        "package p\nfunc f( {}\n",
        "package p\nfunc f() { x := }\n",
        "package p\nfunc f() { if x == T{} { } }\n",
        "package p\nimport \"a\" \"b\"\n",
        "package p\nfunc f() {\n\tx := []int{1, 2\n\t}\n}\n",
        "package p\nfunc f() { a b }\n",
        "package p\nfunc f() { for i := 0; i < n {} }\n",
        "package p\nfunc f()\n{\n}\n",
        "package p\nfunc f() { if x {\n}\nelse {} }\n",
        "package p\ntype T struct { a, int }\n",
        "package p\nvar s = \"open\n",
        "package p\nfunc f() { switch { case: } }\n",
        "package p\nfunc f() { go }\n",
        "package p\nfunc f() { x.(1) }\n",
        "package p\nfunc f() { m := map[string]{} }\n",
        "package p\nfunc f[T]() {}\n",
    ];
    for src in bad {
        let workspace = parse(src);
        assert!(workspace.tree.root().flags & HAS_ERROR != 0, "{src:?} parsed clean: {}", workspace.tree.sexp(&GO, true));
        assert_eq!(workspace.tree.root().kind, SOURCE_FILE);
    }
}

#[test]
fn deep_input_stays_within_the_budget() {
    on_big_stack(|| {
        let deep = [
            format!("package p\nvar x = {}1", "(".repeat(100_000)),
            format!("package p\nvar x = {}y", "-".repeat(100_000)),
            format!("package p\nvar x = {}y", "<-".repeat(100_000)),
            format!("package p\nvar x = {}b", "a + ".repeat(100_000)),
            format!("package p\nvar x {}int", "[]".repeat(100_000)),
            format!("package p\nvar x = {}1{}", "T{".repeat(50_000), "}".repeat(50_000)),
            format!("package p\nfunc f() {{ {} }}", "if a { ".repeat(30_000)),
            format!("package p\nvar x = {}", "func() { ".repeat(30_000)),
            "{".repeat(100_000),
        ];
        for src in deep {
            let mut workspace = Workspace::default();
            let outcome = workspace.parse(src.as_bytes(), &GO, &Budget::default()).unwrap();
            assert!(outcome.exhausted.is_none(), "{}: {}", &src[..30], outcome.describe());
            check(&workspace, src.as_bytes(), &GO);
            assert_eq!(workspace.tree.root().kind, SOURCE_FILE);
        }
    });
}

const SEEDS: &[&str] = &[
    "package cache\n\nimport (\n\t\"sync\"\n\t\"time\"\n)\n\ntype Cache[K comparable, V any] struct {\n\tmu    sync.Mutex\n\titems map[K]entry[V]\n}\n\nfunc (c *Cache[K, V]) Get(key K) (V, bool) {\n\tc.mu.Lock()\n\tdefer c.mu.Unlock()\n\tif e, ok := c.items[key]; ok && time.Now().Before(e.until) {\n\t\treturn e.value, true\n\t}\n\tvar zero V\n\treturn zero, false\n}\n",
    "package main\n\nfunc main() {\n\tch := make(chan int, 3)\n\tgo func() {\n\t\tfor i := range []int{1, 2, 3} {\n\t\t\tch <- i * 2\n\t\t}\n\t\tclose(ch)\n\t}()\n\tfor v := range ch {\n\t\tswitch {\n\t\tcase v > 2:\n\t\t\tprintln(v)\n\t\tdefault:\n\t\t}\n\t}\n}\n",
    "package walk\n\ntype Node interface {\n\tChildren() []Node\n}\n\nfunc Walk(n Node, visit func(Node) bool) {\nouter:\n\tfor _, c := range n.Children() {\n\t\tswitch t := c.(type) {\n\t\tcase nil:\n\t\t\tcontinue outer\n\t\tdefault:\n\t\t\tif !visit(t) {\n\t\t\t\tbreak outer\n\t\t\t}\n\t\t}\n\t\tWalk(c, visit)\n\t}\n}\n",
];

const GO_BYTES: &[u8] = b"()[]{}<>:;,.=+-*/%!&|^~?'\"`\\_0123456789 \n\t xyfuncvartypestructinterfacemapchanifelseforrangeswitchcasereturngo:=<-\xc3\xa9";

#[test]
fn fuzzed_go_terminates_and_keeps_every_invariant() {
    on_big_stack(|| {
        let mut rng = Rng(0x5910_0004_0067_6fff);
        let mut workspace = Workspace::default();
        let budget = Budget::default();
        let mut erroneous = 0;
        const ROUNDS: usize = 3000;
        for round in 0..ROUNDS {
            let mut src = SEEDS[round % SEEDS.len()].as_bytes().to_vec();
            for _ in 0..1 + rng.below(6) {
                let length = src.len();
                mutate(&mut rng, &mut src, GO_BYTES, b"", 0, length);
            }
            let outcome = workspace.parse(&src, &GO, &budget).unwrap();
            assert!(outcome.exhausted.is_none(), "budget ran out on {:?}", String::from_utf8_lossy(&src));
            check(&workspace, &src, &GO);
            assert_eq!(workspace.tree.root().kind, SOURCE_FILE);
            if workspace.tree.root().flags & HAS_ERROR != 0 {
                erroneous += 1;
            }
        }
        assert!(erroneous > ROUNDS / 2, "{erroneous} of {ROUNDS}");
    });
    for seed in SEEDS {
        assert!(clean(seed), "{seed}");
    }
}
