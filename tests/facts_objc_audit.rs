//! Objective-C facts: the audit finds nothing the CST lost, and both readers
//! name the same functions and calls.
//!
//! Run with `cargo test --features "deep parser" --test facts_objc_audit`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The graph of `body` in a file called `file`, read by `reader`. The default
/// reader compares both, and must not fall back or report a loss.
fn build(file: &str, body: &str, reader: Option<&str>) -> String {
    let name = std::thread::current().name().expect("the name of the test").to_string();
    let folder = format!("rg-objc-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join(file), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .args(reader)
        .env("RG_AUDIT", "1")
        .env("RG_LOSSES", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{log}");
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    if reader.is_none() {
        assert!(!log.lines().any(|line| line.starts_with("loss\t")), "{name} loses facts:\n{log}");
        assert!(graph.contains(r#""fallbacks":0"#), "{name} falls back:\n{graph}");
    }
    graph
}

/// Both readers name `functions` in `file`, write `edges` between them, and
/// name nothing called one of `absent`.
#[track_caller]
fn both(file: &str, body: &str, functions: &[&str], edges: &[(&str, &str)], absent: &[&str]) {
    build(file, body, None);
    for reader in ["--lexer", "--deep"] {
        let graph = build(file, body, Some(reader));
        for function in functions {
            assert!(graph.contains(&format!(r#""name":"{function}""#)), "{reader} names no {function} in:\n{graph}");
        }
        for (caller, callee) in edges {
            let edge = format!(r#""caller":"{file}:{caller}","callee":"{file}:{callee}""#);
            assert!(graph.contains(&edge), "{reader} writes no call {caller} -> {callee} in:\n{graph}");
        }
        for function in absent {
            assert!(!graph.contains(&format!(r#""name":"{function}""#)), "{reader} names {function} in:\n{graph}");
        }
    }
}

#[test]
fn messages_and_literals() {
    let body = r##"#import <Foundation/Foundation.h>
static int one(int a) { return a; }
@implementation A
- (void)messages {
    [x setState:a ? b : c];
    [x setState:a ?: c other:d ? [e f] : g];
    [Timing functionWithControlPoints:0.25f :0.1f :p :1.0f];
    [[A b].c d:one(1)];
    y = [A b].c.f;
    y = [self map][@(subtype)];
    [self.items[i].name go:x];
    [k nameFor:a id:x];
    e(@[ @1 ]);
    d = @{ (__bridge id)A: (__bridge id)B, @"k": one(2), PAIR(p) };
    ok = ((BOOL (*)(id, SEL, Class))[self methodForSelector:s])(self, s, c);
    h = (void (^)(int))block;
    m = M(__bridge T, one(3));
    va = va_arg(args, NSString *);
    k = SEL_M(compare:options:);
}
@end
"##;
    both("a.m", body, &["one", "messages"], &[("messages", "one")], &[]);
}

#[test]
fn function_pointer_declarations_with_objc_types() {
    let body = r##"#import <Foundation/Foundation.h>
static int go(int a) { return a; }
void install(void) {
    Result (*imp)(id, SEL, id);
    go(1);
}
"##;
    both("a.m", body, &["go", "install"], &[("install", "go")], &["Result", "imp"]);
}

#[test]
fn statements_and_macros() {
    let body = r##"#import <Foundation/Foundation.h>
static int run(int a) { return a; }
@implementation A
- (void)loops {
    for (int i = 0; i < [a count]; i++) { run(i); }
    for (__strong NSDictionary<NSString *, id> *d in [self all]) run(d);
    @autoreleasepool { run(1); }
    @synchronized (self.lock) { run(2); }
    if (@available(iOS 13.0, *)) { run(3); }
    @try { run(4); } @catch (NSException *e) { run(e); } @finally { run(5); }
}
- (void)macros {
    LOCK(id obj = [_arr objectAtIndex:index]); return obj;
}
- (void)blocks {
    @onExit { [self done]; run(1); };
    guard(x) else { run(2); return; }
    RACBlock block = ^{ return ^(id value, BOOL *stop) { run(value); }; };
    T v = ({ int q = run(1); q; });
    typeof(self) me = self;
    [b swizzle:@selector(reloadData) with:Block { run(it); }];
}
@end
"##;
    both("a.m", body, &["run", "loops", "macros", "blocks"], &[("loops", "run"), ("blocks", "run")], &["onExit", "guard"]);
}

/// A macro in front of the type or behind the stars is no part of the name.
#[test]
fn functions_behind_macros_keep_their_names() {
    let body = r##"#import <Foundation/Foundation.h>
JNIEXPORT JavaVM* JNICALL
GetInstance()
{
    return jvm;
}
static void *JNICALL fourth(int a) {
    return GetInstance();
}
CF_INLINE Boolean
IsInline(CFStringRef str)
{
    return fourth(str);
}
void run(NSUInteger i) {
    fourth(i);
}
static size_t sizes(uint8_t const **data, uint64_t flags)
{
    return 1;
}
"##;
    let names = ["GetInstance", "fourth", "IsInline", "run", "sizes"];
    let edges = [("fourth", "GetInstance"), ("IsInline", "fourth"), ("run", "fourth")];
    both("a.m", body, &names, &edges, &["JNICALL", "Boolean", "size_t", "JavaVM"]);
}

#[test]
fn declarations_of_a_header() {
    let body = r##"#import <Foundation/Foundation.h>
NS_ASSUME_NONNULL_BEGIN
NSString *const kName = @"name";
typedef NS_ENUM(NSUInteger, Mode){
    ModeA,
    ModeB = 3
};
_Pragma("clang diagnostic push") \
_Pragma("clang diagnostic ignored \"-Wstrict-prototypes\"") \
typedef id _Nonnull (^ReduceBlock)();
_Pragma("clang diagnostic pop")
static Set sets[LINES] = { [0 ... (LINES - 1UL)] = SET_INIT };
@interface Helper : NSObject {
@public
    void * scratch[BUFFERS];
    NSUInteger first:1, second:2;
}
@property (nullable, copy, readonly) NSArray *pins
    DEPRECATED_MSG("Using them is not supported, "
                   "and leads to issues.");
- (void)go;
@end
EXTERN id _Nullable Get(NSArray<NSArray *> *array, NSIndexPath *path) WARN_UNUSED;
EXPORT NS_SWIFT_SENDABLE @interface Bar : NSObject
@property int x;
@end
NS_ASSUME_NONNULL_END
"##;
    build("a.h", body, None);
}

#[test]
fn methods_without_a_type_and_named_by_a_macro() {
    let body = r##"#import <Foundation/Foundation.h>
static int go(int a) { return a; }
@implementation Cell
- copyWithZone:(NSZone *)zone
{
    return [super copyWithZone:zone];
}
- init {
    go(1);
    return self;
}
- (void)m8:(BOOL)__unused relaunched ack:(void (^)(void))ack
{
    go(2);
}
@end
"##;
    both("a.m", body, &["go", "copyWithZone", "init", "m8"], &[("init", "go"), ("m8", "go")], &[]);
}

#[test]
fn objective_cpp_values() {
    let body = r##"#import <Foundation/Foundation.h>
static int go(int a) { return a; }
id casts(id object) {
    x = static_cast<id>(object);
    return [reinterpret_cast<id>(object) isKindOfClass: cls];
}
static Obj *nested(Class cls) {
    return reinterpret_cast<Obj *>(swift::allocObject(
        reinterpret_cast<Metadata const *>(cls), go(cls), mask));
}
void storage(Ref *dest) {
    if (auto objc = dyn_cast<Unowned>(dest)) {
        delete objc->storage();
    }
    delete [] dest->list;
    new (&dest->storage) Some(go(1));
    r = ::new (buffer) Slab(size, this);
    q = new int[3];
}
void objects(void) {
    Foo one(a, b);
    std::Vec<int> four(a, b->c);
    const auto id2 = sentry::Handle::current()->tid();
    std::sort(a.begin(), a.end());
    int total = 0, sum = 0;
    l = [&total](int x) -> int { go(x); return 1; };
    m = [&total, sum](const Item &item) { return item.x; };
    try { go(1); } catch (const std::exception &e) { go(2); }
    r = CGRect{.origin = p, .size = go(2)};
}
"##;
    let edges = [("nested", "go"), ("storage", "go"), ("objects", "go")];
    both("a.mm", body, &["go", "casts", "nested", "storage", "objects"], &edges, &["dyn_cast", "Foo", "delete", "sum"]);
}

#[test]
fn objective_cpp_types() {
    let body = r##"#import <Foundation/Foundation.h>
static int go(int a) { return a; }
class Queue : public std::vector<int>, private Foo {
public:
    Queue() = default;
    explicit Queue(int n) : n_(n) {}
    virtual ~Queue() {}
    std::vector<int> all() const;
    virtual void release() = 0;
private:
    int flags : 3;
    mutable std::atomic<int> n;
};
struct Mutex {
    bool operator==(const Mutex &other) const
    {
        return a == other.a;
    }
    int a;
};
template <typename T, typename Func>
auto map(const T &iterable, Func &&func) -> std::vector<decltype(func(std::declval<typename T::value_type>()))>
{
    return go(iterable);
}
static std::function<CGFloat(const Item &)> flex(const CGFloat violation)
{
    return go(0);
}
size_t Attributes::hash() const
{
    return go(1);
}
uintptr_t swift::mask = MASK;
SWIFT_CC(swift) SWIFT_API
Class classOf(Value *value) {
    return go(value);
}
"##;
    both("a.mm", body, &["go", "map", "flex", "hash", "classOf"], &[("map", "go"), ("flex", "go"), ("classOf", "go")], &["SWIFT_CC"]);
}

#[test]
fn macro_prefixed_and_split_receivers_keep_message_calls() {
    let body = r##"#import <Foundation/Foundation.h>
static int makeColor(int r, int g, int b) { return r + g + b; }
@implementation Palette
- (void)initializeColors {
    [mColor s addObject:makeColor(8, 8, 8)];
    [MACRO obj go];
    [MACRO self apply:makeColor(1, 2, 3)];
}
@end
"##;
    both("palette.m", body, &["makeColor", "initializeColors"], &[("initializeColors", "makeColor")], &[]);
}

#[test]
fn preproc_branches_opening_braces_and_literals_keep_all_calls() {
    let body = r##"#import <Foundation/Foundation.h>
static int helper(id x) { return x != nil; }
@implementation Span
- (instancetype)initWithA:(id)a
#if HAS_EXTRA
                    extra:(id)extra
{
    if (self = [self initWithA:a extra:extra]) {
#else
{
    if (self = [self initWithA:a]) {
#endif
        helper(a);
    }
    return self;
}

- (id)startChild:(id)op {
    return [self startChild:op description:nil];
}

- (int)makePair:(id)keyAttrs perm:(int)permanent {
    NSDictionary *pairAttrs = @{
        (__bridge id)kType: (__bridge id)kRSA,
#if TARGET_OS_IPHONE
        (__bridge id)kPub: keyAttrs,
        (__bridge id)kPriv: keyAttrs
#else
        (__bridge id)kPerm: @(permanent)
#endif
    };
    return helper(pairAttrs);
}
@end
"##;
    both(
        "preproc_branches.m",
        body,
        &["helper", "initWithA", "startChild", "makePair"],
        &[("initWithA", "helper"), ("makePair", "helper")],
        &[],
    );
}
