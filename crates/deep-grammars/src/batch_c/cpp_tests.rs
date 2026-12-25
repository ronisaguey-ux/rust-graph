//! What each construct of C++ is read as: a source, a kind, and the text that
//! the first node of the kind spans.

use super::cpp::CPP;
use crate::deep::syntax::ERROR;
use crate::deep::tree::{HAS_ERROR, TOKEN};
use crate::deep::{Budget, Workspace};

/// The texts of the nodes named `kind`, and how many errors the tree has.
fn spans(src: &str, kind: &str) -> (Vec<String>, usize) {
    let mut workspace = Workspace::default();
    let outcome = workspace.parse(src.as_bytes(), &CPP, &Budget::default()).unwrap();
    assert!(outcome.complete(), "{src}");
    let nodes = &workspace.tree.nodes;
    let errors = nodes.iter().filter(|node| node.kind == ERROR || node.flags & HAS_ERROR != 0 && node.flags & TOKEN != 0).count();
    let named = nodes.iter().filter(|node| node.flags & TOKEN == 0 && CPP.name(node.kind) == kind);
    (named.map(|node| src[node.start as usize..node.end as usize].to_string()).collect(), errors)
}

fn reads(table: &[(&str, &str, &str)]) {
    for (src, kind, text) in table {
        let (found, errors) = spans(src, kind);
        assert_eq!(errors, 0, "{src}");
        assert_eq!(found.first().map(String::as_str), Some(*text), "{kind} in {src}");
    }
}

#[test]
fn an_angle_bracket_is_told_by_what_is_around_it() {
    reads(&[
        ("bool f(int a, int b) { return a < b; }", "binary_expression", "a < b"),
        ("bool f() { return a < b && c > d; }", "binary_expression", "a < b && c > d"),
        ("int x = f<int, 3>(y);", "call_expression", "f<int, 3>(y)"),
        ("void f() { std::vector<std::pair<int, int>> v; }", "template_arguments", "<std::pair<int, int>>"),
        ("std::enable_if_t<(n > 0), int> f();", "parenthesized_expression", "(n > 0)"),
        ("void f() { for (int i = 0; i < n; i++) g(i); }", "binary_expression", "i < n"),
    ]);
    assert!(spans("bool f() { return a < b && c > d; }", "template_arguments").0.is_empty());
}

#[test]
fn a_name_is_a_type_by_what_follows_it() {
    reads(&[
        ("void f() { Lock lock(mutex); }", "constructor_declaration", "Lock lock(mutex);"),
        ("void f() { Pack pack(data[i]); }", "constructor_declaration", "Pack pack(data[i]);"),
        ("void f() { Node *next = head; }", "declaration_statement", "Node *next = head;"),
        ("void f() { std::string name; }", "scoped_type_name", "std::string"),
        ("void f() { run(task); }", "call_expression", "run(task)"),
        ("void f() { if (Node *n = head) use(n); }", "parenthesized_expression", "(Node *n = head)"),
        ("void f() { x = (Node *) p; }", "cast_type", "(Node *)"),
        ("void f() { x = (a) * b; }", "binary_expression", "(a) * b"),
        ("void f() { auto [key, value] = pair; }", "structured_binding", "[key, value]"),
        ("int size = sizeof(Node *);", "cast_type", "(Node *)"),
    ]);
}

#[test]
fn members_are_read_with_the_whole_of_their_headers() {
    reads(&[
        ("struct A { A() = default; };", "special_member_declaration", "A() = default;"),
        ("struct A { A(int n) : n_{n} {} int n_; };", "member_initializer_list", ": n_{n}"),
        ("struct A { ~A(); };", "destructor_declaration", "~A();"),
        ("struct A { operator bool() const { return on; } };", "operator_member", "operator bool() const { return on; }"),
        ("struct A { bool operator==(const A &o) const; };", "operator_name", "operator=="),
        ("A &A::operator=(A &&o) noexcept { return *this; }", "noexcept_spec", "noexcept"),
        ("template <class T> Box<T>::Box(T t) : t_(t) {}", "scoped_member_definition", "Box<T>::Box(T t) : t_(t) {}"),
        ("auto f(int n) -> std::string { return s; }", "trailing_return", "-> std::string"),
        ("struct A { int (*done)(int); };", "parenthesized_declarator", "(*done)"),
        ("struct A final : public B<int>, C { };", "base_clause", ": public B<int>, C"),
        ("km operator\"\"_km(long double d);", "operator_name", "operator\"\"_km"),
    ]);
}

#[test]
fn a_macro_is_told_by_where_it_stands() {
    reads(&[
        ("NAMESPACE_BEGIN\nnamespace a { }", "macro_line", "NAMESPACE_BEGIN"),
        ("class A { Q_OBJECT\npublic:\n int n; };", "macro_line", "Q_OBJECT"),
        ("PUSH_WARNINGS(4100 4200)\nint x;", "macro_line", "PUSH_WARNINGS(4100 4200)"),
        ("class A { PRIVATE_UNLESS_TESTED:\n int n; };", "macro_access_specifier", "PRIVATE_UNLESS_TESTED:"),
        ("class API_EXPORT Widget { };", "class_specifier", "class API_EXPORT Widget { }"),
        ("TEST_F(Vector, Grows) { grow(); }", "macro_block", "TEST_F(Vector, Grows) { grow(); }"),
        ("int x = EXPECT_THROW({ stop(); }, E);", "compound_statement", "{ stop(); }"),
        ("static INLINE int f() { return 1; }", "macro_specifier", "INLINE"),
    ]);
}

#[test]
fn newer_forms_are_read_too() {
    reads(&[
        ("template <class T> concept Small = sizeof(T) < 8;", "template_parameter_list", "<class T>"),
        ("template <class T> requires Small<T> void f(T t) {}", "requires_clause", "requires Small<T>"),
        ("bool b = requires(T t) { t.size(); };", "requires_expression", "requires(T t) { t.size(); }"),
        ("auto l = [&, n = 1](auto x) mutable { return x; };", "lambda_capture", "[&, n = 1]"),
        ("auto x = (... && xs);", "parenthesized_expression", "(... && xs)"),
        ("[[nodiscard]] int f();", "standard_attribute", "[[nodiscard]]"),
        ("auto n = a <=> b;", "binary_expression", "a <=> b"),
        ("auto r = R\"x(a \")\" b)x\";", "string", "R\"x(a \")\" b)x\""),
    ]);
}

/// Two headers of one function: the body belongs to the first.
#[test]
fn the_pieces_of_one_statement_are_read_from_the_first_branch() {
    let src = "#if A\nint f(int a) {\n#else\nint f(long a) {\n#endif\n  return g(a);\n}\nint after;\n";
    let (functions, errors) = spans(src, "function_definition");
    assert_eq!((functions.len(), errors), (1, 0));
    let whole = "#if A\nint f() { return 1; }\n#else\nint f() { return 2; }\n#endif\n";
    assert_eq!(spans(whole, "function_definition"), (vec!["int f() { return 1; }".into(), "int f() { return 2; }".into()], 0));
}

/// Nesting that no program has ends too. An unoptimized build has large frames,
/// so it runs on a stack of its own.
#[test]
fn deep_nesting_ends() {
    let nested = || {
        for (open, close) in [("(", ")"), ("{", "}"), ("[", "]"), ("a<", ">"), ("f(", ")"), ("[] {", "}"), ("new a[", "]"), ("(a) ", "")] {
            let src = format!("int x = {}1{};", open.repeat(20_000), close.repeat(20_000));
            let mut workspace = Workspace::default();
            workspace.parse(src.as_bytes(), &CPP, &Budget::default()).unwrap();
            assert!(!workspace.tree.nodes.is_empty(), "{open}");
        }
    };
    std::thread::Builder::new().stack_size(64 << 20).spawn(nested).unwrap().join().unwrap();
}
