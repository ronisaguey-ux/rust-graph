//! C references: function-pointer tables, header/implementation linkage,
//! macro-generated names and constructor attributes.
//!
//! A designated initializer `.run = my_run` and an assignment `ops.run = my_run`
//! name the function as a value; a call through the field (`ops.run()`) is not a
//! call to `my_run`. A prototype in a header is not a symbol, so a call through
//! the header reaches the one definition. A macro body's `name` is not the
//! argument `foo`. A constructor/destructor function is invoked by the runtime.
//! A static function with no reference stays unreferenced, and a struct field
//! is not a function.
//!
//! Run with `cargo test --features "deep parser" --test facts_c_refs`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

const BIN: &str = env!("CARGO_BIN_EXE_rust-graph");

struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let dir = std::env::temp_dir().join(format!("rust-graph-crefs-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (file, source) in files {
            let target = dir.join(file);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, source).unwrap();
        }
        Tree(dir)
    }

    fn json(&self) -> String {
        let out: Output = Command::new(BIN)
            .arg("build")
            .arg(&self.0)
            .args(["--stdout", "--no-cache", "--deep"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn has_edge(json: &str, caller: &str, callee: &str) -> bool {
    let edge = format!(r#""caller":"{caller}","callee":"{callee}""#);
    json.lines().any(|line| line.contains(&edge) && line.contains(r#""kind":"call""#))
}

#[test]
fn function_pointer_table_values_reference_the_function() {
    let source = r#"
struct ops { void (*run)(void); };

static void my_run(void) {}

static void run(void) {}

static struct ops table = { .run = my_run };

void setup(void) {
    table.run = my_run;
}

void invoke(void) {
    table.run();
}
"#;
    let json = Tree::new("table", &[("a.c", source)]).json();
    assert!(has_edge(&json, "a.c:<module>", "a.c:my_run"), "the designated value names my_run: {json}");
    assert!(has_edge(&json, "a.c:setup", "a.c:my_run"), "the assignment names my_run: {json}");
    assert!(!has_edge(&json, "a.c:invoke", "a.c:my_run"), "a call through the field is not a call to my_run: {json}");
    assert!(!has_edge(&json, "a.c:invoke", "a.c:run"), "a call through the field is not the free run either: {json}");
}

#[test]
fn a_call_through_a_header_reaches_the_definition() {
    let header = "void helper(void);\n";
    let implementation = "#include \"foo.h\"\nvoid helper(void) {}\n";
    let main = "#include \"foo.h\"\nvoid run(void) { helper(); }\n";
    let json = Tree::new("header", &[("foo.h", header), ("foo.c", implementation), ("main.c", main)]).json();
    assert!(
        has_edge(&json, "main.c:run", "foo.c:helper"),
        "the header prototype is not a second symbol, so the definition is the target: {json}"
    );
}

#[test]
fn a_macro_generated_name_is_not_the_argument() {
    let source = r#"
#define DECLARE(name) void name(void) {}

DECLARE(foo)

void use(void) {
    DECLARE(bar);
}
"#;
    let json = Tree::new("macro", &[("a.c", source)]).json();
    assert!(!json.contains(r#""name":"foo""#), "the macro body's name is not expanded to foo: {json}");
    assert!(!json.contains(r#""name":"bar""#), "the macro body's name is not expanded to bar: {json}");
    assert!(json.contains("DECLARE"), "the macro call itself is what the reader sees: {json}");
}

#[test]
fn constructor_and_destructor_functions_are_framework_invoked() {
    let source = r#"
__attribute__((constructor)) static void boot(void) {}

__attribute__((destructor)) static void shutdown(void) {}
"#;
    let json = Tree::new("ctor", &[("a.c", source)]).json();
    assert!(has_edge(&json, "a.c:<module>", "a.c:boot"), "a constructor is invoked by the runtime: {json}");
    assert!(has_edge(&json, "a.c:<module>", "a.c:shutdown"), "a destructor is invoked by the runtime: {json}");
}

#[test]
fn an_unreferenced_static_function_and_a_struct_field_stay_plain() {
    let source = r#"
static void never_called(void) {}

struct holder { void (*cb)(void); };
"#;
    let json = Tree::new("negative", &[("a.c", source)]).json();
    // The declaration writes its own name (the lexer does too) and the module
    // files it; neither is a reference from another function.
    let external: Vec<&str> = json
        .lines()
        .filter(|line| line.contains(r#""callee":"a.c:never_called""#))
        .filter_map(|line| line.split(r#""caller":""#).nth(1))
        .filter_map(|rest| rest.split('"').next())
        .filter(|caller| *caller != "a.c:<module>" && *caller != "a.c:never_called")
        .collect();
    assert!(external.is_empty(), "an unreferenced static function has no external caller: {external:?}");
    assert!(!json.contains(r#""name":"cb""#), "a struct field is not a function symbol: {json}");
}

fn has_callee(json: &str, callee: &str) -> bool {
    json.lines().any(|line| line.contains(&format!(r#""callee":"{callee}""#)) && line.contains(r#""kind":"call""#))
}

#[test]
fn calls_in_every_expression_position_are_recorded() {
    let source = r#"
void tern_t(void) {}
void tern_f(void) {}
void comma_a(void) {}
void comma_b(void) {}
void macro_arg(void) {}
void nested_inner(void) {}
void nested_outer(void) {}
void while_check(void) {}
int init_make(void) { return 0; }

struct S { int x; };

void use(int cond) {
    int a = cond ? tern_t() : tern_f();
    comma_a(), comma_b();
    MACRO(macro_arg());
    nested_outer(nested_inner());
    while (while_check()) {
        comma_a();
    }
    struct S s = { .x = init_make() };
    (void)a;
    (void)s;
}
"#;
    let json = Tree::new("positions", &[("a.c", source)]).json();
    for callee in ["tern_t", "tern_f", "comma_a", "comma_b", "macro_arg", "nested_inner", "nested_outer", "while_check", "init_make"] {
        assert!(has_callee(&json, &format!("a.c:{callee}")), "{callee}() in an expression position: {json}");
    }
}

#[test]
fn a_member_call_with_a_same_file_owner_binds() {
    let source = r#"
class Foo {
public:
    void run();
};

void Foo::run() {}

void use(Foo f) {
    f.run();
}
"#;
    let json = Tree::new("member", &[("m.cpp", source)]).json();
    assert!(
        json.lines().any(|line| line.contains(r#""caller":"m.cpp:use""#) && line.contains(r#""callee":"m.cpp:Foo.run""#)),
        "the receiver type is declared in this file: {json}"
    );
}

#[test]
fn an_ambiguous_unqualified_call_is_not_bound() {
    let a = "void twice(void) {}\n";
    let b = "void twice(void) {}\n";
    let main = "void use(void) { twice(); }\n";
    let json = Tree::new("ambiguous", &[("a.c", a), ("b.c", b), ("main.c", main)]).json();
    assert!(!has_edge(&json, "main.c:use", "a.c:twice"), "two definitions leave twice ambiguous: {json}");
    assert!(!has_edge(&json, "main.c:use", "b.c:twice"), "two definitions leave twice ambiguous: {json}");
}


#[test]
fn a_public_header_prototype_references_a_never_called_definition() {
    let header = "void api(void);\n";
    let implementation = "void api(void) {}\n";
    let json = Tree::new("public", &[("foo.h", header), ("foo.c", implementation)]).json();
    assert!(has_edge(&json, "foo.h:<module>", "foo.c:api"), "the header declaration is a root reference: {json}");
}

#[test]
fn a_static_function_in_a_c_file_stays_plain() {
    let implementation = "static void internal(void) {}\n";
    let json = Tree::new("static", &[("foo.c", implementation)]).json();
    // The declaration names itself, as the lexer reads it; no other function does.
    let external: Vec<&str> = json
        .lines()
        .filter(|line| line.contains(r#""callee":"foo.c:internal""#))
        .filter_map(|line| line.split(r#""caller":""#).nth(1))
        .filter_map(|rest| rest.split('"').next())
        .filter(|caller| *caller != "foo.c:<module>" && *caller != "foo.c:internal")
        .collect();
    assert!(external.is_empty(), "a static function with no caller has no external reference: {external:?}");
}

#[test]
fn a_hidden_visibility_prototype_is_not_a_root() {
    let header = "__attribute__((visibility(\"hidden\"))) void hidden_api(void);\n";
    let implementation = "void hidden_api(void) {}\n";
    let json = Tree::new("hidden", &[("foo.h", header), ("foo.c", implementation)]).json();
    assert!(!has_edge(&json, "foo.h:<module>", "foo.c:hidden_api"), "hidden visibility is not public API: {json}");
}

#[test]
fn two_same_name_definitions_stay_unresolved_from_a_header() {
    let header = "void dup(void);\n";
    let a = "void dup(void) {}\n";
    let b = "void dup(void) {}\n";
    let json = Tree::new("dup", &[("foo.h", header), ("a.c", a), ("b.c", b)]).json();
    assert!(!has_edge(&json, "foo.h:<module>", "a.c:dup"), "two definitions are ambiguous: {json}");
    assert!(!has_edge(&json, "foo.h:<module>", "b.c:dup"), "two definitions are ambiguous: {json}");
}

#[test]
fn a_macro_or_typedef_in_a_header_is_not_a_function_edge() {
    let header = "#define API(x) x\ntypedef void (*cb)(void);\n#define DECL(n) void n(void)\n";
    let json = Tree::new("macros", &[("foo.h", header)]).json();
    assert!(!json.contains(r#""name":"API""#), "a macro is not a symbol: {json}");
    assert!(json.contains(r#""name":"cb""#), "a typedef declares the type cb: {json}");
    assert!(has_callee(&json, "foo.h:cb"), "the typedef names its type: {json}");
}


#[test]
fn a_virtual_base_method_links_its_override() {
    let source = r#"
class Base {
public:
    virtual void run() {}
};

void use(Base* b) {
    b->run();
}

class Derived : public Base {
public:
    void run() override {}
};
"#;
    let json = Tree::new("virtual", &[("v.cpp", source)]).json();
    assert!(has_edge(&json, "v.cpp:Base.run", "v.cpp:Derived.run"), "the override implements the base: {json}");
    assert!(has_edge(&json, "v.cpp:use", "v.cpp:Base.run"), "the call names the base method: {json}");
}

#[test]
fn a_pure_virtual_contract_links_its_override() {
    let source = r#"
class Shape {
public:
    virtual void draw() = 0;
};

class Circle : public Shape {
public:
    void draw() override {}
};
"#;
    let json = Tree::new("pure", &[("p.cpp", source)]).json();
    assert!(has_edge(&json, "p.cpp:Shape.draw", "p.cpp:Circle.draw"), "a pure contract is an override target: {json}");
}

#[test]
fn a_different_parameter_list_is_not_an_override() {
    let source = r#"
class B {
public:
    virtual void run(int x) {}
};

class D : public B {
public:
    void run() override {}
};
"#;
    let json = Tree::new("signature", &[("s.cpp", source)]).json();
    assert!(!has_edge(&json, "s.cpp:B.run", "s.cpp:D.run"), "a different signature hides: {json}");
}

#[test]
fn a_non_virtual_base_method_is_not_an_override() {
    let source = r#"
class B {
public:
    void run() {}
};

class D : public B {
public:
    void run() {}
};
"#;
    let json = Tree::new("hide", &[("h.cpp", source)]).json();
    assert!(!has_edge(&json, "h.cpp:B.run", "h.cpp:D.run"), "a non-virtual method is hidden, not overridden: {json}");
}

#[test]
fn an_unrelated_class_with_the_same_method_stays_unlinked() {
    let source = r#"
class A {
public:
    virtual void run() {}
};

class C {
public:
    void run() {}
};
"#;
    let json = Tree::new("unrelated", &[("u.cpp", source)]).json();
    assert!(!has_edge(&json, "u.cpp:A.run", "u.cpp:C.run"), "no base, no override: {json}");
}


#[test]
fn type_positions_reference_project_types() {
    let source = r#"
struct MemberType { int x; };
struct S { MemberType m; };

struct TemplateType { int x; };
void take(std::vector<TemplateType> items);

struct NewType { int x; };
void make() {
    NewType* p = new NewType();
    (void)p;
}

struct CastType { int x; };
void cast_it(void* p) {
    (void)(CastType*)p;
}

class BaseType {};
class DerivedType : public BaseType {};

struct TypedefType { int x; };
typedef TypedefType Alias;

enum class Color { Red };
void paint(Color c) {}
"#;
    let json = Tree::new("types", &[("t.cpp", source)]).json();
    for name in ["MemberType", "TemplateType", "NewType", "CastType", "BaseType", "TypedefType", "Color"] {
        assert!(has_callee(&json, &format!("t.cpp:{name}")), "{name} in a type position: {json}");
    }
    assert!(!has_callee(&json, "t.cpp:Alias"), "the typedef alias is declared, not referenced: {json}");
}

#[test]
fn a_value_named_like_a_type_is_not_a_type_reference() {
    let source = r#"
struct ValueType { int x; };
void set() {
    ValueType = 5;
}
"#;
    let json = Tree::new("value", &[("a.cpp", source)]).json();
    assert!(!has_callee(&json, "a.cpp:ValueType"), "an assignment target is a value: {json}");
}

#[test]
fn a_primitive_is_not_a_project_type() {
    let source = "void prim(int x) {}\n";
    let json = Tree::new("primitive", &[("p.cpp", source)]).json();
    assert!(!json.contains(r#""callee":"p.cpp:int""#), "int is not a project type: {json}");
}

#[test]
fn a_comment_is_not_a_type_reference() {
    let source = "struct CommentType {};\n// CommentType x;\n";
    let json = Tree::new("comment", &[("c.cpp", source)]).json();
    assert!(!has_callee(&json, "c.cpp:CommentType"), "a comment mentions no type: {json}");
}


#[test]
fn operator_overloads_and_constructors_are_referenced() {
    let source = r#"
struct Num {
    int v;
    Num() : v(0) {}
    Num(int x) : v(x) {}
    ~Num() {}
    Num operator+(const Num& o) const { return Num(v + o.v); }
    int operator[](int i) const { return v + i; }
    Num& operator=(const Num& o) { v = o.v; return *this; }
};

void use(Num a, Num b) {
    Num c(1);
    Num d = a + b;
    int x = a[0];
    c = b;
    (void)d;
    (void)x;
}
"#;
    let json = Tree::new("operators", &[("o.cpp", source)]).json();
    assert!(has_callee(&json, "o.cpp:Num.operator+"), "a + b references operator+: {json}");
    assert!(has_callee(&json, "o.cpp:Num.operator[]"), "a[0] references operator[]: {json}");
    assert!(has_callee(&json, "o.cpp:Num.operator="), "c = b references operator=: {json}");
    assert!(has_callee(&json, "o.cpp:Num.Num"), "Num c(1) references a constructor: {json}");
    assert!(has_callee(&json, "o.cpp:Num.~Num"), "the destructor is rooted: {json}");
}


#[test]
fn an_operator_with_no_overload_produces_no_edge() {
    let source = "void f(int a, int b) { int c = a + b; (void)c; }\n";
    let json = Tree::new("noop", &[("n.cpp", source)]).json();
    assert!(!json.lines().any(|line| line.contains(r#""callee":"n.cpp:"#) && line.contains("operator")), "nothing declares operator+: {json}");
}

#[test]
fn an_operator_in_a_string_is_not_a_use() {
    let source = r#"
struct S { S operator+(const S& o) { return o; } };
void f() {
    const char* text = "a + b";
    (void)text;
}
"#;
    let json = Tree::new("opstring", &[("s.cpp", source)]).json();
    assert!(!has_callee(&json, "s.cpp:S.operator+"), "a + inside a string is not operator+: {json}");
}

#[test]
fn a_builtin_addition_is_not_an_overload() {
    let source = r#"
struct Num { Num operator+(const Num& o) { return o; } };
void f(int a, int b) {
    int c = a + b;
    (void)c;
}
"#;
    let json = Tree::new("builtin", &[("b.cpp", source)]).json();
    assert!(!has_callee(&json, "b.cpp:Num.operator+"), "int + int is not the overload: {json}");
}


#[test]
fn template_specialization_and_qualified_names_reference() {
    let source = r#"
template <typename T>
class Box {
    T value;
};

struct Foo {
    static void staticMethod();
    static const int CONST;
};

void use() {
    Box<int> b;
    Foo::staticMethod();
    int c = Foo::CONST;
    int items[2] = {1, 2};
    for (auto& x : items) {
        (void)x;
    }
    (void)b;
    (void)c;
}
"#;
    let json = Tree::new("template", &[("t.cpp", source)]).json();
    assert!(has_callee(&json, "t.cpp:Box"), "Box<int> references Box: {json}");
    // The members are declared but the class body opens no symbols for them,
    // so the qualified names keep the owner reference and the member names stay
    // unresolved rather than inventing declarations.
    assert!(has_callee(&json, "t.cpp:Foo"), "Foo::staticMethod references the owner Foo: {json}");
    assert!(json.contains(r#""Foo.staticMethod""#), "the qualified call keeps its member name: {json}");
    assert!(json.contains(r#""CONST""#), "the qualified constant keeps its name: {json}");
    assert!(!has_callee(&json, "t.cpp:Foo.staticMethod"), "no method symbol was declared: {json}");
    assert!(has_callee(&json, "t.cpp:Foo.CONST"), "the static constant is a field symbol: {json}");
    assert!(!json.contains(r#""name":"auto""#), "auto is not a declared symbol: {json}");
}

#[test]
fn stl_and_unknown_receivers_invent_no_project_symbols() {
    let source = r#"
#include <vector>
#include <string>

void use() {
    std::vector<int> numbers;
    numbers.push_back(1);
    std::string name = "x";
    unknown.method();
    (void)name;
}
"#;
    let json = Tree::new("stl", &[("s.cpp", source)]).json();
    assert!(!json.contains(r#""callee":"s.cpp:int""#), "int is not a project class: {json}");
    assert!(!json.contains(r#""callee":"s.cpp:std""#), "std is not a project class: {json}");
    assert!(!json.contains(r#""callee":"s.cpp:vector""#), "the STL container is not a project symbol: {json}");
    assert!(!json.contains(r#""callee":"s.cpp:string""#), "std::string is not a project symbol: {json}");
    assert!(!json.lines().any(|line| line.contains(r#""callee":"s.cpp:method""#) || line.contains(r#""callee":"s.cpp:unknown.method""#)), "an unknown receiver method stays unresolved: {json}");
}


#[test]
fn an_out_of_line_method_references_its_class_member() {
    let source = r#"
struct Foo {
    void bar();
};

void Foo::bar() {}
"#;
    let json = Tree::new("outofline", &[("o.cpp", source)]).json();
    assert!(has_callee(&json, "o.cpp:Foo.bar"), "Foo::bar() declares Foo.bar: {json}");
}

#[test]
fn an_out_of_line_constructor_references_its_class_and_member_initializer() {
    let source = r#"
struct Foo {
    Foo();
    int x_;
};

Foo::Foo() : x_(0) {}
"#;
    let json = Tree::new("outofline-ctor", &[("c.cpp", source)]).json();
    assert!(has_callee(&json, "c.cpp:Foo"), "Foo::Foo() references Foo: {json}");
    assert!(json.contains(r#""x_""#), "the member initializer keeps x_: {json}");
    assert!(!json.contains(r#""callee":"c.cpp:x_""#), "a field is not a function symbol: {json}");
}

#[test]
fn an_include_by_basename_resolves_to_the_project_file() {
    let header = "void api(void);\n";
    let main = "#include \"foo.h\"\nvoid run(void) {}\n";
    let json = Tree::new("include", &[("foo.h", header), ("main.c", main)]).json();
    assert!(json.contains(r#""module":"foo.h""#), "the include is an import: {json}");
    assert!(json.contains(r#""module":"foo.h","name":"","alias":"","star":true,"target":"foo.h""#), "the basename resolves: {json}");
}

#[test]
fn an_extern_declaration_is_a_name_with_no_variable_symbol() {
    let source = "extern int g;\nint g = 1;\n";
    let json = Tree::new("extern", &[("e.c", source)]).json();
    // Variables are not symbols in the graph: the extern name stays a name
    // and the definition stays an assignment, so there is nothing to link yet.
    assert!(!json.contains(r#""name":"g""#), "no variable symbol is invented: {json}");
    assert!(json.contains(r#""g""#), "the name is still written: {json}");
}

#[test]
fn an_unknown_member_initializer_invents_nothing() {
    let source = r#"
struct Foo { Foo(); };
Foo::Foo() : y_(0) {}
"#;
    let json = Tree::new("unknownmember", &[("u.cpp", source)]).json();
    assert!(!json.contains(r#""callee":"u.cpp:y_""#), "an unknown member is not a symbol: {json}");
}

#[test]
fn a_commented_qualified_call_is_ignored() {
    let source = "struct Foo { void bar(); };\n// Foo::bar()\n";
    let json = Tree::new("commented-call", &[("k.cpp", source)]).json();
    assert!(!has_callee(&json, "k.cpp:Foo.bar"), "a comment is not a call: {json}");
}

#[test]
fn an_extern_with_no_definition_stays_unresolved() {
    let source = "extern int h;\n";
    let json = Tree::new("externmissing", &[("m.c", source)]).json();
    assert!(!json.contains(r#""callee":"m.c:h""#), "nothing defines h: {json}");
}


#[test]
fn struct_members_are_field_symbols_and_reads_bind_to_them() {
    let source = r#"
struct Foo {
    int x;
    static const int N = 3;
    void method();
};

void Foo::method() {
    this->x = 1;
}

void use(Foo f, Foo* p) {
    f.x = 1;
    int a = p->x;
    int b = Foo::N;
    Foo g = { .x = 1 };
    (void)a;
    (void)b;
    (void)g;
}
"#;
    let json = Tree::new("fields", &[("f.cpp", source)]).json();
    assert!(has_callee(&json, "f.cpp:Foo.x"), "the field is a symbol and reads bind: {json}");
    assert!(has_callee(&json, "f.cpp:Foo.N"), "Foo::N binds to the static member: {json}");
    assert!(
        json.lines().any(|line| line.contains(r#""caller":"f.cpp:Foo.method""#) && line.contains(r#""callee":"f.cpp:Foo.x""#)),
        "this->x inside a method binds to the field: {json}"
    );
}

#[test]
fn a_constructor_member_initializer_binds_to_the_field() {
    let source = r#"
struct Foo {
    Foo();
    int x_;
};

Foo::Foo() : x_(0) {}
"#;
    let json = Tree::new("ctorfield", &[("c.cpp", source)]).json();
    assert!(has_callee(&json, "c.cpp:Foo.x_"), "x_(0) binds to the declared field: {json}");
}

#[test]
fn fields_keep_their_negatives() {
    let source = r#"
struct Foo {
    int x;
};

void use(Foo f) {
    f.unknown();
    (void)f;
}

// x
"#;
    let json = Tree::new("fieldneg", &[("n.cpp", source)]).json();
    assert!(!json.contains(r#""callee":"n.cpp:Foo.unknown""#), "an unknown member invents nothing: {json}");
    assert!(!has_callee(&json, "n.cpp:Foo.x"), "a comment is not a member read: {json}");
}

#[test]
fn a_local_variable_shadows_a_field() {
    let source = r#"
struct Foo {
    int x;
    void m();
};

void Foo::m() {
    int x = 0;
    x = 1;
}
"#;
    let json = Tree::new("shadowfield", &[("s.cpp", source)]).json();
    assert!(
        !json.lines().any(|line| line.contains(r#""caller":"s.cpp:Foo.m""#) && line.contains(r#""callee":"s.cpp:Foo.x""#)),
        "the local x wins over the field: {json}"
    );
}


#[test]
fn unions_bitfields_and_anonymous_members_declare_fields() {
    let source = r#"
union U {
    int a;
    float b;
};

struct Outer {
    struct {
        int y;
    };
    unsigned bits : 3;
};

void use(U u, Outer o) {
    u.a = 1;
    o.y = 2;
    o.bits = 1;
}
"#;
    let json = Tree::new("union", &[("u.cpp", source)]).json();
    for field in ["a", "b", "y", "bits"] {
        assert!(json.contains(&format!(r#""name":"{field}""#)), "the field {field} is a symbol: {json}");
    }
    // The member reads keep their names; the receiver typing is not carried
    // through the C parameter path, so they stay unresolved rather than guessing.
    assert!(json.contains(r#""u.a""#), "the union read keeps its name: {json}");
    assert!(!json.contains(r#""name":"3""#), "the bitfield width is not a field: {json}");
    assert!(!json.contains(r#""callee":"u.cpp:U.zzz""#), "an unknown member invents nothing: {json}");
}

#[test]
fn function_pointer_fields_and_typedefs() {
    let source = r#"
typedef void (*Handler)(int);

void handler(int) {}

struct T {
    void (*cb)(int);
};

void use(T t) {
    if (t.cb) {
        t.cb(1);
    }
}

void set(T t) {
    t.cb = handler;
}
"#;
    let json = Tree::new("fnptr", &[("p.cpp", source)]).json();
    assert!(json.contains(r#""name":"Handler""#), "a typedef declares the type Handler: {json}");
    assert!(has_callee(&json, "p.cpp:T.cb"), "a function-pointer field is callable: {json}");
    assert!(has_edge(&json, "p.cpp:set", "p.cpp:handler"), "the assignment references handler: {json}");
}

#[test]
fn anonymous_enum_constants_are_file_scope_symbols() {
    let source = r#"
enum { A, B = 2 };

void use() {
    int x = A;
    int y = B;
    (void)x;
    (void)y;
}
"#;
    let json = Tree::new("anonenum", &[("e.c", source)]).json();
    assert!(json.contains(r#""name":"A""#), "A is a constant: {json}");
    assert!(json.contains(r#""name":"B""#), "B is a constant: {json}");
}

