//! C++ and C facts: what the line reader and the CST write for the same
//! source, and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_cpp`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(file: &str, body: &str, reader: Option<&str>) -> String {
    let name = format!("rg-cpp-{}-{file}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(name);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join(file), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .args(reader)
        .env("RG_AUDIT", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout).expect("UTF-8 output")
}

/// The CST reader is chosen for `body`, and both readers write `facts`.
#[track_caller]
fn both(file: &str, body: &str, facts: &[&str]) {
    let audited = build(file, body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{file} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(file, body, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
    }
}

#[test]
fn an_angle_bracket_opens_arguments_or_compares() {
    let body = r##"template <class T, bool = (sizeof(T) > 4)> struct Wide { };
template <class... Ts> void pass(Ts &&...ts) { sink(std::forward<Ts>(ts)...); }
bool less(int a, int b) { return a < b && b > size<int>(); }
auto made = std::vector<std::pair<int, int>>{};
"##;
    both("angle.cpp", body, &[r#"["sink",2"#, r#"["std.forward",2"#, r#"["size",3"#, r#"["a",4,["made"]"#]);
}

#[test]
fn operators_and_conversions_are_members_with_a_name() {
    let body = r##"struct Reverse : base {
  explicit operator bool() const { return check(); }
  Reverse operator--(int) { return static_cast<Reverse>(base::operator--(1)); }
  int &operator[](int n) const { return *(this->operator+(n)); }
};
"##;
    both(
        "operators.cpp",
        body,
        &[
            r#""name":"operatorbool","owner":"Reverse""#,
            r#""name":"operator--","owner":"Reverse""#,
            r#""name":"operator[]","owner":"Reverse""#,
            r#"["base.operator--",3"#,
            r#"["self.operator+",4"#,
        ],
    );
}

#[test]
fn every_declarator_has_its_own_value() {
    let body = r##"void run() {
  Matcher<const Set &> m = Contains(3);
  const Param &matcher = GetParam(), other = Next(m);
  std::array<int, 4> bytes = fill(1);
  bool ::std::flag = ready();
  size_t last = (size_t)0x7f;
}
"##;
    both(
        "declarators.cc",
        body,
        &[r#"["a",2,["m"]"#, r#"["a",3,["matcher"]"#, r#"["a",3,["other"]"#, r#"["a",4,["bytes"]"#, r#"["ready",5"#, r#"["a",6,["last"]"#],
    );
}

#[test]
fn macros_stand_where_no_declaration_would() {
    let body = r##"NAMESPACE_BEGIN
namespace detail
{
class Json {
  PRIVATE_UNLESS_TESTED:
  JSON_HEDLEY_NON_NULL(2)
  static INLINE int size(const char *s) noexcept { return count(s); }
  Q_DISABLE_COPY(Json)
};
}
PUSH_WARNINGS(4100 4200)
NAMESPACE_END
"##;
    both("macros.hpp", body, &[r#""name":"size","owner":"Json""#, r#"["count",7"#]);
    let body = r##"TEST_F(VectorTest, Grows) {
  EXPECT_CALL(mock, Bar(_)).WillOnce([](int n) { return n * 2; });
  EXPECT_THROW({ grow(-1); }, std::bad_alloc);
}
"##;
    both("test.cc", body, &[r#""name":"TEST_F""#, r#"["EXPECT_CALL",2"#, r#"["Bar",2"#, r#"["grow",3"#]);
}

#[test]
fn an_object_is_made_where_no_parameter_can_stand() {
    let body = r##"void run() {
  Pack pack(data[at]);
  llvm::Ref<const void *> args(first<const Key *>(pack), 2);
  ::release(args);
}
"##;
    both("objects.cpp", body, &[r#"["a",2,["pack"]"#, r#"["a",3,["args"]"#, r#"["first",3"#, r#"["release",4"#]);
}

/// A parenthesized constructor argument that is no parameter declaration
/// stays a construction: `typename T::U(d.str(e), e.len)` names no
/// declarator, so the line keeps its value and calls.
#[test]
fn a_type_argument_that_is_no_declarator_is_constructed() {
    let body = r##"template <typename BasicJsonType>
void construct_leaf(const node &e, const document_data &d) {
  BasicJsonType value(typename BasicJsonType::string_t(d.str(e), e.len));
  use(value);
}
"##;
    let audited = build("materialize.cpp", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "materialize.cpp falls back:\n{audited}");
    assert!(audited.contains(r#""recoveries":0"#), "materialize.cpp has recoveries:\n{audited}");
    let deep = build("materialize.cpp", body, Some("--deep"));
    for fact in [r#"["a",3,["value"]"#, r#"["d.str",3"#, r#"["e.len",3"#, r#"["use",4"#] {
        assert!(deep.contains(fact), "--deep writes no {fact} in:\n{deep}");
    }
}

/// Two headers of one function open one body.
#[test]
fn the_branches_of_an_if_may_be_pieces_of_a_function() {
    let body = "#if WIDE\nint measure(long a) {\n#else\nint measure(int a) {\n#endif\n  return weigh(a);\n}\nint after() { return measure(1); }\n";
    both("branches.cpp", body, &[r#""name":"measure""#, r#"["weigh",6"#, r#""name":"after""#, r#"["measure",8"#]);
}

/// `int (*done)(int early);` declares a field, and calls nothing named `int`.
#[test]
fn a_field_of_a_function_type_is_no_call() {
    let body = r##"struct handler {
  CURLcode (*setup)(struct easy *data, struct conn *c);
  CURLcode (*done)(struct easy *data, bool early);
};
char *join(const char *fmt, ...) MUST_CHECK PRINTF_LIKE(1, 2);
int run(struct handler *h) { return h->setup(h->data, sys$assign(0)); }
"##;
    both("handler.h", body, &[r#"["h.setup",6"#, r#"["sys$assign",6"#]);
    assert!(!build("handler.h", body, Some("--lexer")).contains(r#"["CURLcode",2"#));
}

/// The callee of a member call is not one more use of the member.
#[test]
fn a_member_call_is_recorded_once() {
    let body = "int all(Node *p) {\n  p->first(1);\n  int x = p->second(2);\n  return *(this->third(p->fourth(3)));\n}\n";
    for reader in ["--lexer", "--deep"] {
        let graph = build("member.cpp", body, Some(reader));
        for call in [r#"["p.first",2"#, r#"["p.second",3"#, r#"["self.third",4"#, r#"["p.fourth",4"#] {
            assert_eq!(graph.matches(call).count(), 1, "{reader}: {call} in:\n{graph}");
        }
    }
}

/// Neither reader recurses on template arguments or on `requires` terms.
#[test]
fn long_type_expressions_end() {
    both("deep.cpp", &format!("int x = {}1{};\n", "a<".repeat(5000), ">".repeat(5000)), &[]);
    let terms = "B<T> && ".repeat(4000);
    both("wide.cpp", &format!("template <class T> requires A<T> && {terms}C<T> void f(T t) {{ g(t); }}\n"), &[r#"["g",1"#]);
}

/// An immediately-invoked lambda keeps the names from its body.
#[test]
fn an_immediately_invoked_lambda_keeps_its_body_names() {
    let body = r##"constexpr auto lut = [] {
  std::array<int, 4> table{};
  int count = 0;
  bool ok = true;
  for (int i = 0; i < 4; i++) {
    if (ok) {
      table[i] = count++;
    }
  }
  return table;
}();
"##;
    both("iife.hpp", body, &[r#"["a",1,["lut"]"#, r#"["n","table"]"#, r#"["n","int"]"#, r#"["n","bool"]"#]);
}

/// C++20 `requires` expressions keep compound requirements, qualified calls
/// (including calls in template arguments), assignment requirements, and
/// multi-segment `requires` clauses without falling back.
#[test]
fn requires_expressions_keep_calls_and_assignments() {
    let body = r##"template <class From, class To>
concept convertible = is_conv_v<From, To> && requires { static_cast<To>(std::declval<From>()); };

template <class T>
concept bounded = requires {
  { T::min() } -> same_as<int>;
  requires bool_constant<T::is_bounded()>::value;
};

template <class L, class R>
concept writable = requires(L lhs, R&& rhs, int n) {
  { lhs = std::forward<R>(rhs) } -> same_as<L>;
  *lhs = std::forward<R>(rhs);
  { lhs += n } -> same_as<L&>;
};

template <class T>
  requires
    requires { typename T::value_type; } &&
    is_valid_v<typename T::value_type>
struct Wrapper {
  using type = typename T::value_type;
};
"##;
    both(
        "concepts.hpp",
        body,
        &[
            r#"["a",2,["convertible"]"#,
            r#"["a",5,["bounded"]"#,
            r#"["a",11,["writable"]"#,
            r#"["a",12,["lhs"]"#,
            r#"["a",13,["lhs"]"#,
            r#"["a",14,["lhs"]"#,
        ],
    );
}

/// Parenthesized macro-suppression calls (`(std::numeric_limits<T>::max)()`,
/// `(std::max)(a, b)`, `(min)(a, b)`) and unparenthesized templated qualified
/// calls (`std::numeric_limits<T>::max() - base`) keep their scope, template
/// argument, and callee names without falling back.
#[test]
fn parenthesized_and_templated_qualified_calls_keep_scope_names() {
    let body = r##"constexpr std::size_t sat =
    ((std::numeric_limits<std::size_t>::max)() - base) / (rate == 0 ? 1 : rate);
constexpr std::size_t plain = std::numeric_limits<std::size_t>::max() - base;
int clamped(int a, int b) {
    return (std::max)(a, b) + (min)(a, b);
}
"##;
    both(
        "paren_template_call.hpp",
        body,
        &[
            r#"["a",1,["sat"]"#,
            r#"["a",3,["plain"]"#,
            r#"["n","std.numeric_limits"]"#,
            r#"["n","std.size_t"]"#,
            r#"["n","max"]"#,
            r#"["n","std.max"]"#,
            r#"["n","min"]"#,
        ],
    );
}

/// General C/C++ constructs found in stdlib/runtime headers: attributes in type
/// qualifiers and before `extern "C"`, macro-headed enum blocks, defer-style
/// macro blocks, pointer-to-member function arrays, qualified macro declarators,
/// global placement `::new`, `decltype(...)` template args, `sizeof` on
/// constant-parameter templates, enum initializers, lambda call arguments,
/// string-macro concatenation, and calling-convention macro prefixes.
#[test]
fn stdlib_header_attributes_macros_placement_new_and_lambdas_agree() {
    let cpp_body = r##"__attribute__((weak, visibility("hidden")))
extern "C"
char force_load_sym = 0;

using FnAlias = CALL_CC(fast) ResultType(size_t flags, Context *ctx);
void CALL_CC(fast) exported_entry(Context *ctx);

ENUM_MACRO(uint16_t, Kind) {
    KIND_NONE = 0,
    KIND_ONE = 1,
};

typedef ENUM_MACRO(uint8_t, Encoding) {
    ENC_OMIT = 0xff,
    ENC_A = 'A',
} Encoding;

static constexpr int Bits = Traits<decltype(Union<Ts...>::Val)>::Bits;
static constexpr size_t InlineBytes = MaxBytes - sizeof(SmallVec<T, 0>);
static constexpr size_t SlabCap = 1024 - Alloc<0, nullptr, Cfg>::headerSize();
const char path_buf[] = L"" FIXED_PATH_MACRO;

struct Runner {
    enum : uint32_t {
        MASK_A = 0x7,
        MASK_B = 0x8,
        MASK_ALL = MASK_A | MASK_B,
        MASK_INV = ~MASK_ALL,
    };

    template <size_t... Ns>
    int &get() const {
        int *(Runner::*Fns[])() const = { &Runner::helper<Ns>... };
        for (auto &fn : Fns)
            if (int *p = (this->*fn)())
                return *p;
        unreachable_call("end");
    }

    void push(int x) {
        lock_mutex(&mtx);
        DEFER_BLOCK { unlock_mutex(&mtx); };
        uint64_t leeway;
        auto rec = ::new (alloc_buf) Record(x);
        ::new ((void*) this->end()) T(::std::move(this->back()));
        bool ok = waiter.wait([&] {
            val = Value.load(std::memory_order_relaxed);
            return check_ready(val);
        });
    }
};

ssize_t __attribute__((noinline))
read_safe(void *to, const void *from, size_t len) {
    memcpy(to, from, len);
    return len;
}

CALL_CC(fast)
int
static escalate_impl(void *task) {
    log_msg("escalate", task);
    return 0;
}

const Meta ns::META_SYM(EMPTY_TAG) = {
    { &WITNESS_SYM(EMPTY_TAG) },
    { Kind::Tuple, 0, nullptr }
};
"##;
    both(
        "stdlib_constructs.hpp",
        cpp_body,
        &[
            r#"["a",18,["Bits"]"#,
            r#"["a",19,["InlineBytes"]"#,
            r#"["a",20,["SlabCap"]"#,
            r#"["a",21,["path_buf"]"#,
            r#"["n","FIXED_PATH_MACRO"]"#,
            r#"["n","nullptr"]"#,
            r#"["n","MASK_ALL"]"#,
            r#"["n","MASK_INV"]"#,
            "unreachable_call",
            "unlock_mutex",
            "Record",
            "memcpy",
            "log_msg",
            "WITNESS_SYM",
        ],
    );

    let c_body = r##"#ifdef __cplusplus
extern "C" [[noreturn]]
#endif
void exit_now(int);
CALL_CC(fast) void enqueue_job(Job *job);
"##;
    both("stdlib_c_constructs.h", c_body, &[]);
}

/// Angle-bracket project includes (`#include <pkg/detail/helper.hpp>`) are
/// extracted as C++ imports and resolved across files by both readers, while
/// bare standard library and single-name system headers are ignored.
#[test]
fn angle_bracket_project_includes_resolve_in_cpp() {
    let name = format!("rg-cpp-angle-inc-{}", std::process::id());
    let dir = std::env::temp_dir().join(name);
    let inc = dir.join("include").join("pkg").join("detail");
    std::fs::create_dir_all(&inc).expect("temp include dir");
    std::fs::write(inc.join("helper.hpp"), "int compute_answer(int x) { return x + 1; }\n").expect("write header");
    let main_cpp = r##"#include <vector>
#include <cstdint>
#include <stdio.h>
#include <pkg/detail/helper.hpp> /* not <pkg/detail/fake.hpp> */

int run(int n) {
    return compute_answer(n);
}
"##;
    std::fs::write(dir.join("main.cpp"), main_cpp).expect("write main.cpp");

    for reader in [None, Some("--lexer"), Some("--deep")] {
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().expect("UTF-8 path"), "--no-cache", "--stdout"])
            .args(reader)
            .env("RG_AUDIT", "1")
            .output()
            .expect("binary runs");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
        if reader.is_none() {
            assert!(graph.contains(r#""fallbacks":0"#), "angle includes fell back:\n{graph}");
        }
        assert!(
            graph.contains(r#""module":"pkg/detail/helper.hpp""#)
                && graph.contains(r#""target":"include/pkg/detail/helper.hpp""#),
            "{reader:?}: missing resolved angle-bracket import:\n{graph}"
        );
        assert!(
            graph.contains(r#""callee":"include/pkg/detail/helper.hpp:compute_answer""#),
            "{reader:?}: missing cross-file call via angle-bracket include:\n{graph}"
        );
        for excluded in [r#""module":"vector""#, r#""module":"cstdint""#, r#""module":"stdio.h""#, "fake.hpp"] {
            assert!(!graph.contains(excluded), "{reader:?}: unexpected import {excluded}:\n{graph}");
        }
    }
    std::fs::remove_dir_all(&dir).expect("remove temp dir");
}

/// Member and free operator overloads resolve through the cached operator and
/// variable-type indices without falling back.
#[test]
fn operator_overloads_resolve_for_typed_variables() {
    let body = r##"struct Vec2 {
    int x;
    int operator[](int idx) const { return idx; }
    int operator()(int scale) const { return x * scale; }
};
Vec2 operator+(const Vec2 &a, const Vec2 &b) { return a; }

int use_vec(Vec2 v, Vec2 w) {
    Vec2 sum = v + w;
    return sum[0] + sum(2);
}
"##;
    let audited = build("ops_cache.cpp", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "ops_cache.cpp fell back:\n{audited}");
    let deep = build("ops_cache.cpp", body, Some("--deep"));
    for fact in [r#"["operator+",9"#, r#"["Vec2.operator[]",10"#, r#"["Vec2.operator()",10"#] {
        assert!(deep.contains(fact), "--deep missing {fact} in:\n{deep}");
    }
}

/// C++20 direct-list-initialisation with designated initialisers (`T x{ .f = v };`)
/// binds the declared variable rather than treating `.f = v` as a block statement,
/// so both readers agree with zero fallbacks.
#[test]
fn cpp_designated_brace_initialiser_agrees_between_readers() {
    let body = r##"namespace spec {
struct Fields {
    bool sign;
    bool locale;
};

inline constexpr Fields kBool{.locale = true, .sign = false};
inline constexpr Fields kIntegral{
    .sign   = true,
    .locale = true,
};

enum class Align { Left, Right };

template <class CharT>
struct Parser {
    Align alignment;
};

template <class CharT>
struct Formatter {
    Parser<CharT> parser_{.alignment = Align::Right};
};
}
"##;
    let audited = build("designated_init.hpp", body, None);
    assert!(
        audited.contains(r#""fallbacks":0"#),
        "designated_init.hpp fell back:\n{audited}"
    );
}
