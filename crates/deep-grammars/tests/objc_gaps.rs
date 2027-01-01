//! Objective-C and Objective-C++ the grammar once left error nodes in: every
//! source parses whole, and the node that names the construct is there.

use deep_grammars::batch_c::objc::OBJC;
use deep_grammars::deep::{Budget, Workspace};

/// `source` has no error node, and its tree holds every one of `nodes`.
#[track_caller]
fn whole(source: &str, nodes: &[&str]) {
    let mut workspace = Workspace::default();
    workspace.parse(source.as_bytes(), &OBJC, &Budget::default()).expect("the source parses");
    let tree = workspace.tree.sexp(&OBJC, false);
    assert!(!tree.contains("ERROR") && !tree.contains("MISSING"), "{source}\n{tree}");
    for node in nodes {
        assert!(tree.contains(node), "no {node} in\n{source}\n{tree}");
    }
}

/// The statements stand in a function.
#[track_caller]
fn body(statements: &str, nodes: &[&str]) {
    whole(&format!("void f(id a) {{\n{statements}\n}}\n"), nodes);
}

#[test]
fn a_function_behind_a_macro_or_with_one_is_a_function() {
    whole("void run(NSUInteger i) { go(i); }\n", &["(function_definition"]);
    whole("CF_INLINE Boolean\nIsInline(CFStringRef str)\n{ return go(str); }\n", &["(compound_statement"]);
    whole("JNIEXPORT JavaVM* JNICALL\nGetInstance()\n{ return jvm; }\n", &["(export_macro_function"]);
    whole("static void *JNICALL fourth(int a) { go(a); }\n", &["(function_definition"]);
    whole("static void xf(m, x)\nfloat m[4][4];\nfloat x;\n{ go(x); }\n", &["(compound_statement"]);
}

#[test]
fn a_property_keeps_the_macro_behind_its_name() {
    let source = "@interface A : NSObject\n@property (copy) NSArray *pins\n    DEPRECATED_MSG(\"no, \" \"never.\");\n@end\n";
    whole(source, &["(objc_interface"]);
}

#[test]
fn members_of_an_interface() {
    whole("@interface A : NSObject {\n@public\n  void * scratch[N];\n  NSUInteger a:1, b:2;\n}\n- (void)go;\n@end\n", &["(objc_interface"]);
    whole("@implementation A\n- copyWithZone:(NSZone *)zone { return self; }\n- init { return self; }\n@end\n", &["(objc_method_definition"]);
}

#[test]
fn casts_and_scoped_calls_of_objective_cpp() {
    body("return [reinterpret_cast<id>(a) isKindOfClass: cls];", &["(message", "(template_call"]);
    body("return cast<Obj *>(swift::make(cast<Meta const *>(cls), size(cls), mask));", &["(scoped_identifier", "(template_call"]);
}

#[test]
fn new_and_delete() {
    body("delete a->storage();", &["(delete_expression"]);
    body("delete [] a->list;\ndelete a;", &["(empty_brackets"]);
    body("new (&a->storage) Some(x);", &["(new_placement"]);
    body("auto r = ::new (buffer) Slab(size, this);", &["(new_placement"]);
    // Outside C++ both are names.
    body("[a new];\n[a delete];\n[a delete:b new:c];", &["(message"]);
    whole("Foo *new(int size) { return delete(size); }\n", &["(call_expression"]);
    whole("@interface A\n- (void)delete NS_UNAVAILABLE;\n- (id)new NS_UNAVAILABLE;\n@end\n", &["(objc_interface"]);
}

#[test]
fn a_type_of_objective_cpp() {
    whole("struct A {\n  mutable std::atomic<int> n;\n  A () : a(1), b{2} {}\n  A (const A&) = delete;\n  int a;\n};\n", &["(cpp_constructor"]);
    whole("class G { public: virtual void release() = 0; };\n", &["(access_label"]);
    whole("bool operator==(const A &a, const A &b) { return true; }\n", &["(user_function"]);
    whole("template <typename T>\nauto map(const T &x) -> std::vector<T> { return go(x); }\n", &["(trailing_return"]);
}

#[test]
fn a_range_designator_and_a_pragma() {
    whole("static Set s[N] = { [0 ... (N - 1UL)] = INIT };\n", &["(initializer_list"]);
    whole("_Pragma(\"clang diagnostic push\") \\\ntypedef id _Nonnull (^Block)();\n", &["typedef"]);
}

#[test]
fn preproc_branches_opening_shared_braces_keep_following_methods() {
    let source = r#"@implementation Span
- (instancetype)initWithA:(id)a
#if HAS_EXTRA
                    extra:(id)extra
{
    if (self = [self initWithA:a extra:extra]) {
#else
{
    if (self = [self initWithA:a]) {
#endif
        _a = a;
    }
    return self;
}

- (id)startChild:(id)op {
    return [self startChild:op description:nil];
}
@end
"#;
    whole(source, &["(objc_method_definition", "(message"]);
}

#[test]
fn preproc_branches_inside_objc_collection_literals() {
    let source = r#"static int makePair(id label, int permanent, id keyAttrs) {
    NSDictionary *pairAttrs = @{
        (__bridge id)kType: (__bridge id)kRSA,
#if TARGET_OS_IPHONE
        (__bridge id)kPub: keyAttrs,
        (__bridge id)kPriv: keyAttrs
#else
        (__bridge id)kPerm: @(permanent)
#endif
    };
    NSArray *items = @[
        label
#if TARGET_OS_IPHONE
        , keyAttrs
#else
        @(permanent)
#endif
    ];
    return checkErr(pairAttrs, items);
}
"#;
    whole(source, &["(dictionary_group", "(array_group", "(call_expression"]);
}
