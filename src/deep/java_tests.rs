//! Tests of the Java grammar on the runtime `rust-graph` compiles: exact trees,
//! malformed input, depth and mutation. The grammar is `deep-grammars`'
//! `batch_a/java.rs`, whose own tests read its fixtures.

use super::budget::Budget;
use super::java::*;
use super::parser::Workspace;
use super::tests::{check, mutate, on_big_stack, Rng};
use super::tree::HAS_ERROR;

fn parse(src: &str) -> Workspace {
    let mut workspace = Workspace::default();
    let outcome = workspace.parse(src.as_bytes(), &JAVA, &Budget::default()).unwrap();
    assert!(outcome.complete(), "{src:?}: {}", outcome.describe());
    check(&workspace, src.as_bytes(), &JAVA);
    workspace
}

fn named(src: &str) -> String {
    parse(src).tree.sexp(&JAVA, true)
}

fn clean(src: &str) -> bool {
    parse(src).tree.root().flags & HAS_ERROR == 0
}

/// The expression in `class A { Object v = SRC; }`.
fn expression(src: &str) -> String {
    let tree = named(&format!("class A {{ Object v = {src}; }}"));
    let prefix = "(program (class_declaration class identifier (class_body (field_declaration identifier (variable_declarator identifier ";
    tree.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(")))))")).unwrap_or_else(|| panic!("{src}: {tree}")).to_string()
}

#[test]
fn an_error_stays_inside_its_construct() {
    // A missing initializer is an error inside its declaration; the next
    // statement and the next method survive whole.
    assert_eq!(
        named("class A {\n  void f() { int x = ; g(); }\n  void h() {}\n}\n"),
        "(program (class_declaration class identifier (class_body (method_declaration void identifier (formal_parameters) (block (local_variable_declaration int (variable_declarator identifier (ERROR MISSING))) (expression_statement (method_invocation identifier (arguments))))) (method_declaration void identifier (formal_parameters) (block)))))"
    );
    // An unclosed parenthesis costs its own `if`, not the next method or class.
    let tree = named("class A {\n  void f() { if (x { y(); } }\n  void h() {}\n}\nclass B {}\n");
    assert!(tree.contains("(parenthesized_expression UNCLOSED identifier (ERROR"), "{tree}");
    assert!(tree.ends_with("(method_declaration void identifier (formal_parameters) (block)))) (class_declaration class identifier (class_body)))"), "{tree}");
    // A bad token inside an argument list stays in that list.
    assert_eq!(
        named("class A { void f() { g(1, #, 2); h(); } }\n"),
        "(program (class_declaration class identifier (class_body (method_declaration void identifier (formal_parameters) (block (expression_statement (method_invocation identifier (arguments integer_literal (ERROR UNKNOWN) integer_literal))) (expression_statement (method_invocation identifier (arguments))))))))"
    );
}

#[test]
fn operators_nest_by_precedence() {
    let cases = [
        ("a + b * c", "(binary_expression identifier (binary_expression identifier identifier))"),
        ("a * b + c", "(binary_expression (binary_expression identifier identifier) identifier)"),
        ("a || b && c == d", "(binary_expression identifier (binary_expression identifier (binary_expression identifier identifier)))"),
        ("a >> 2 > b", "(binary_expression (binary_expression identifier integer_literal) identifier)"),
        ("a >>> 1", "(binary_expression identifier integer_literal)"),
        ("x >>= 1", "(assignment_expression identifier integer_literal)"),
        ("x = y = z", "(assignment_expression identifier (assignment_expression identifier identifier))"),
        ("a ? b : c ? d : e", "(ternary_expression identifier identifier (ternary_expression identifier identifier identifier))"),
        ("(String) o", "(cast_expression (cast_type identifier) identifier)"),
        ("(int) -x", "(cast_expression (cast_type int) (unary_expression identifier))"),
        ("(a) + b", "(binary_expression (parenthesized_expression identifier) identifier)"),
        ("x -> x + 1", "(lambda_expression identifier (binary_expression identifier integer_literal))"),
        ("(a, b) -> a", "(lambda_expression (lambda_parameters identifier identifier) identifier)"),
        ("o instanceof String s && s.isEmpty()", "(binary_expression (instanceof_expression identifier instanceof identifier identifier) (method_invocation (field_access identifier identifier) (arguments)))"),
        ("List.<String>of()", "(method_invocation identifier (type_arguments identifier) identifier (arguments))"),
        ("String[]::new", "(method_reference (array_access identifier (index)) new)"),
        ("Class<?>[]::new", "(method_reference (array_access (generic_type identifier (type_arguments (wildcard))) (index)) new)"),
        ("new int[]{1, 2}", "(object_creation_expression new int (dimensions_expr) (array_initializer integer_literal integer_literal))"),
        ("a.new B()", "(qualified_creation identifier (object_creation_expression new identifier (arguments)))"),
        ("Outer.this.x", "(field_access (qualified_this identifier this) identifier)"),
        ("int.class", "(class_literal int class)"),
        ("!a[0]++", "(unary_expression (update_expression (array_access identifier (index integer_literal))))"),
    ];
    for (src, want) in cases {
        assert_eq!(expression(src), want, "{src:?}");
    }
}

#[test]
fn declarations_and_members() {
    assert!(clean("package a.b;\nimport java.util.*;\nimport static java.lang.Math.max;\n@SuppressWarnings({\"a\", \"b\"})\npublic final class A<T extends Comparable<? super T> & Serializable> extends B<T> implements C, D {\n  private static final Map<String, List<int[]>> M = new HashMap<>();\n  int a[] = {1, 2}, b;\n  static { init(); }\n  { inst(); }\n  public A(T t) throws IOException { super(t); this.t = t; }\n  @Override public <R> R map(Function<? super T, ? extends R> f, String... rest) { return f.apply(t); }\n  abstract void g();\n  class Inner {}\n  interface I { default void m() {} int X = 1; }\n}\n"));
    assert!(clean("public sealed interface Shape permits Circle, Square {}\nrecord Point<T>(int x, @Nullable T y) implements Shape {\n  Point { if (x < 0) throw new IllegalArgumentException(); }\n  static Point<Void> origin() { return new Point<>(0, null); }\n}\nenum Color implements I { RED(1) { void f() {} }, GREEN, ; Color() {} Color(int x) {} }\n@interface Ann { String value() default \"\"; int[] n() default {1}; }\nnon-sealed class Square implements Shape {}\n"));
    assert!(clean("@Deprecated\nopen module a.b {\n  requires transitive java.base;\n  requires static c;\n  exports a.b to c, d;\n  opens e;\n  uses f.G;\n  provides f.G with h.I, j.K;\n}\n"));
    // JSpecify type annotations, as Spring writes them.
    assert!(clean("class A {\n  String @Nullable [] a;\n  Cache.@Nullable ValueWrapper w;\n  void f(Object @Nullable ... args, Function<@Nullable ? super K, ? extends V> g) {}\n}\n"));
    // Contextual keywords stay names.
    assert!(clean("class A { void f() { int record = 1, yield = 2, sealed = 3, permits = 4, when = 5, module = 6; var var = record + yield; } }\n"));
}

#[test]
fn statements_and_switches() {
    let tree = named("class A { int f(Object o) { switch (o) { case 1: case 2: a(); break; default: b(); } return switch (o) { case Integer i when i > 0 -> 1; case Point(int x, var y) -> x; case null, default -> { yield 0; } }; } }\n");
    assert!(tree.contains("(switch_block (switch_block_statement_group (switch_label case integer_literal) (switch_label case integer_literal) (expression_statement (method_invocation identifier (arguments))) (break_statement break)) (switch_block_statement_group (switch_label default) (expression_statement (method_invocation identifier (arguments)))))"), "{tree}");
    assert!(tree.contains("(switch_rule (switch_label case (type_pattern identifier identifier) (guard when (binary_expression identifier integer_literal))) (expression_statement integer_literal))"), "{tree}");
    assert!(tree.contains("(switch_rule (switch_label case (record_pattern identifier (record_pattern_body (type_pattern int identifier) (type_pattern identifier identifier)))) (expression_statement identifier))"), "{tree}");
    assert!(tree.contains("(switch_rule (switch_label case null default) (block (yield_statement yield integer_literal)))"), "{tree}");
    // `_` is a component of a record nobody reads, and no type.
    let tree = named("class A { void f() { switch (o) { case Pair(_, var b) -> g(b); } } }\n");
    assert!(tree.contains("(record_pattern identifier (record_pattern_body (unnamed_pattern identifier) (type_pattern identifier identifier)))"), "{tree}");
    // `case A ->` is a case with a constant, not a lambda.
    assert!(named("class A { void f() { switch (e) { case A -> g(); } } }\n").contains("(switch_rule (switch_label case identifier) (expression_statement (method_invocation identifier (arguments))))"));
    assert!(clean("class A { void f() throws Exception {\n  outer: for (int i = 0, j = 1; i < n; i++, j--) { for (String s : list) { if (s == null) continue outer; else break; } }\n  do x++; while (x < 3);\n  try (var in = open(); out) { } catch (IOException | RuntimeException e) { } finally { }\n  synchronized (this) { assert x > 0 : \"msg\"; }\n  List<Map<String, int[]>> m = new ArrayList<>();\n  final int[][] grid = new int[3][];\n  Runnable r = () -> {};\n  class Local {}\n  record R(int a) {}\n  label: ;\n} }\n"));
}

#[test]
fn lexing_literals_and_joined_angles() {
    let workspace = parse("class A { Object o = List<List<String>>; long n = 0x1F_FFL + 0b1010 + 017 + 1_000; double d = 1.5e-3f + .5 + 1. + 0x1.8p3; char c = '\\''; String s = \"\\\"\" + \"\"\"\n  text \"\"\"; }");
    let kinds: Vec<&str> = (0..workspace.tokens.len()).filter(|&at| !JAVA.is_trivia(workspace.tokens.kind[at])).map(|at| JAVA.name(workspace.tokens.kind[at])).collect();
    assert_eq!(&kinds[6..13], ["identifier", "<", "identifier", "<", "identifier", ">joined", ">"]);
    let literals: Vec<&str> = kinds.iter().copied().filter(|kind| kind.ends_with("literal") || *kind == "text_block").collect();
    assert_eq!(
        literals,
        ["integer_literal", "integer_literal", "integer_literal", "integer_literal", "floating_point_literal", "floating_point_literal", "floating_point_literal", "floating_point_literal", "character_literal", "string_literal", "text_block"]
    );
}

/// Malformed inputs: each must report an error, and keep its root.
#[test]
fn malformed_inputs_report_errors() {
    let bad = [
        "class A { void f( {} }\n",
        "class A { int x = ; }\n",
        "class { }\n",
        "class A { void f() { x. ; } }\n",
        "class A { void f() { a + ; } }\n",
        "class A { void f() { for (int i = 0; i < n) {} } }\n",
        "class A { String s = \"open\n; }\n",
        "import a.b\nclass A {}\n",
        "class A { void f() { switch (x) { case -> 1; } } }\n",
        "class A { List<String x; }\n",
        "class A { void f() throws { } }\n",
        "class A extends { }\n",
        "enum E { A, B; void f( }\n",
        "class A { void f() { try { } } }\n",
        "class A { @ int x; }\n",
        "class A { void f() { int[] a = new int[; } }\n",
        "class A { void f() { x = (int) ; } }\n",
    ];
    for src in bad {
        let workspace = parse(src);
        assert!(workspace.tree.root().flags & HAS_ERROR != 0, "{src:?} parsed clean: {}", workspace.tree.sexp(&JAVA, true));
        assert_eq!(workspace.tree.root().kind, PROGRAM);
    }
}

#[test]
fn deep_input_stays_within_the_budget() {
    on_big_stack(|| {
        let deep = [
            format!("class A {{ int x = {}1; }}", "(".repeat(100_000)),
            format!("class A {{ int x = {}y; }}", "-".repeat(100_000)),
            format!("class A {{ int x = {}y; }}", "(int) ".repeat(50_000)),
            format!("class A {{ int x = {}b; }}", "a + ".repeat(100_000)),
            format!("class A {{ Object x = {}y; }}", "a -> ".repeat(50_000)),
            format!("class A {{ int x = {}0; }}", "a ? b : ".repeat(50_000)),
            format!("class A {{ {}T{} x; }}", "List<".repeat(50_000), ">".repeat(50_000)),
            format!("class A {{ void f() {{ {} }} }}", "if (a) ".repeat(50_000)),
            format!("class A {{ int[] x = {}1{}; }}", "{".repeat(50_000), "}".repeat(50_000)),
            "{".repeat(100_000),
        ];
        for src in deep {
            let mut workspace = Workspace::default();
            let outcome = workspace.parse(src.as_bytes(), &JAVA, &Budget::default()).unwrap();
            assert!(outcome.exhausted.is_none(), "{}: {}", &src[..30], outcome.describe());
            check(&workspace, src.as_bytes(), &JAVA);
            assert_eq!(workspace.tree.root().kind, PROGRAM);
        }
    });
}

const SEEDS: &[&str] = &[
    "package cache;\n\nimport java.util.*;\n\npublic final class Cache<K, V> {\n    private final Map<K, V> items = new HashMap<>();\n\n    public synchronized V get(K key, Function<? super K, ? extends V> load) {\n        V value = items.get(key);\n        if (value == null) {\n            value = load.apply(key);\n            items.put(key, value);\n        }\n        return value;\n    }\n}\n",
    "class Shapes {\n    sealed interface Shape permits Circle, Square {}\n    record Circle(double r) implements Shape {}\n    record Square(double side) implements Shape {}\n\n    static double area(Shape s) {\n        return switch (s) {\n            case Circle c when c.r() > 0 -> Math.PI * c.r() * c.r();\n            case Square(double side) -> side * side;\n            default -> 0;\n        };\n    }\n}\n",
    "public class Main {\n    public static void main(String[] args) throws Exception {\n        int total = 0;\n        for (int i = 0; i < args.length; i++) {\n            try {\n                total += Integer.parseInt(args[i]) >>> 1;\n            } catch (NumberFormatException e) {\n                System.err.println(\"bad: \" + e.getMessage());\n            }\n        }\n        List<String> names = Arrays.stream(args).map(String::trim).filter(s -> !s.isEmpty()).toList();\n    }\n}\n",
];

const JAVA_BYTES: &[u8] = b"()[]{}<>:;,.=+-*/%!&|^~?@'\"\\_0123456789 \n\t xyclassvoidintnewreturnifelseforswitchcasepublicstaticfinal->::\xc3\xa9";

#[test]
fn fuzzed_java_terminates_and_keeps_every_invariant() {
    on_big_stack(|| {
        let mut rng = Rng(0x5910_0004_006a_76ff);
        let mut workspace = Workspace::default();
        let budget = Budget::default();
        let mut erroneous = 0;
        const ROUNDS: usize = 3000;
        for round in 0..ROUNDS {
            let mut src = SEEDS[round % SEEDS.len()].as_bytes().to_vec();
            for _ in 0..1 + rng.below(6) {
                let length = src.len();
                mutate(&mut rng, &mut src, JAVA_BYTES, b"", 0, length);
            }
            let outcome = workspace.parse(&src, &JAVA, &budget).unwrap();
            assert!(outcome.exhausted.is_none(), "budget ran out on {:?}", String::from_utf8_lossy(&src));
            check(&workspace, &src, &JAVA);
            assert_eq!(workspace.tree.root().kind, PROGRAM);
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
