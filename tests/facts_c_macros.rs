//! C and C++ sources whose macros stand where the grammar has no rule for a
//! name: what both readers write, and that the audit finds nothing lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_c_macros`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

fn build(file: &str, body: &str, reader: Option<&str>) -> String {
    let name = format!("rg-macros-{}-{file}{}", std::process::id(), reader.unwrap_or("--both"));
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
fn a_macro_beside_a_declarator_hides_no_name() {
    let body = r##"static const char name[] SECTION() USED = "node";
struct EXPORTED node { int id; char *text ALIGN(8); unsigned : 4; };
int count(UNUSED struct node *item, OUT int **sizes) { return total(item); }
void (CALL *hook)(int code) = NULL;
"##;
    both("beside.c", body, &[r#""name":"count""#, r#"["total",3"#]);
}

#[test]
fn lines_of_macros_stand_before_a_declaration() {
    let body = r##"BEGIN_DECLS(draw)
MACHINE(any)
RESULT(int) draw(struct font *f);
int run(void) { return start(1); }
"##;
    both("lines.c", body, &[r#""name":"run""#, r#"["start",4"#]);
}

#[test]
fn a_string_may_be_made_of_macros() {
    let body = r##"const char *format = PREFIX "u";
const char PRIVATE(names)[] =
  NAME_A
  NAME_B;
void show(int n) { print(PREFIX "u", n); }
"##;
    both("string.c", body, &[r#"["n","PREFIX"]"#, r#"["n","NAME_B"]"#, r#"["print",5"#]);
}

#[test]
fn a_body_with_a_statement_holds_no_members() {
    let body = r##"MODULE_START(engine)
{
	entry *made;

	persist(ARGUMENTS);
	made = enter(kind);
	made->create = object_new;
	MODULE(types)(ARGUMENTS);
	return SUCCESS;
}
"##;
    both("body.c", body, &[r#"["persist",5"#, r#"["enter",6"#, r#"["n","object_new"]"#]);
}

#[test]
fn elements_of_a_list_may_carry_their_own_comma() {
    let body = r##"static const entry class_methods[] = {
	METHOD(zone, make, info_make, IS_PUBLIC|IS_STATIC)
	RAW("count", zone_count, info_count)
	END
};
void fill(void) { set(&value, zone::SHORT); }
"##;
    both("list.h", body, &[r#"["METHOD",2"#, r#"["RAW",3"#, r#"["set",6"#, r#""lang":"CPP""#]);
}

#[test]
fn an_old_function_is_told_from_a_product() {
    let body = r##"int
add(a, b)
	int a;
	char *b;
{
	return size(b) + a;
}
int mask(int x, int y) { return keep(x & y) + scale(x * y) + (WIDE long *)(x)[0]; }
"##;
    both("old.c", body, &[r#"["size",6"#, r#"["keep",8"#, r#"["scale",8"#]);
}

#[test]
fn a_loop_over_a_braced_condition_keeps_its_header() {
    let body = r##"/* first */ #include "zone.h"
void walk(int n) {
	int i;
	for (i = first(n); i < n; i++)
		if (check(i)) {
			visit(i);
		}
}
"##;
    both("loop.c", body, &[r#"["first",4"#, r#"["check",5"#, r#"["visit",6"#, "zone.h"]);
}

#[test]
fn fields_of_an_event_stand_without_commas() {
    let body = r##"EVENT(open, ARGS(int a), FIELDS(field(int, a) field(int, b)))
int run(void) { return start(1); }
"##;
    both("fields.c", body, &[r#""name":"run""#, r#"["start",2"#]);
}

#[test]
fn an_assembly_template_reads_its_names_and_calls() {
    let body = r##"int halt(int code) {
	asm (LOCK "xchg " WIDTH(4) "\n" : "=r" (code) : "0" (next(code)));
	return code;
}
"##;
    both("asm.c", body, &[r#"["next",2"#, r#"["WIDTH",2"#, r#"["n","LOCK"]"#]);
}

#[test]
fn includes_name_their_file_and_not_their_comment() {
    let body = "#include_next <stdio.h>\n#include \"node.h\" /* not \"other.h\" */\nint run(void) { return 0; }\n";
    let graph = build("includes.c", body, None);
    assert!(graph.contains(r#""fallbacks":0"#), "{graph}");
    assert!(graph.contains(r#""module":"node.h""#) && !graph.contains("other.h"), "{graph}");
}

#[test]
fn attributes_of_an_interface_are_no_members() {
    let body = r##"typedef struct _NODE {
    unsigned long count;
    [size_is(count)] unsigned char *bytes;
} NODE;
int run(void) { return start(1); }
"##;
    both("interface.c", body, &[r#""name":"run""#, r#"["start",5"#]);
}

#[test]
fn a_variable_of_an_unnamed_enum_keeps_its_value() {
    let body = r##"enum { PLAIN, FANCY } style = PLAIN;
int pick(void) {
    static enum { NO, YES = 2 } want = NO;
    return want;
}
"##;
    both("enum.c", body, &[r#"["a",1,["style"],["n","PLAIN"]"#, r#"["a",3,["want"],["n","NO"]"#]);
}

#[test]
fn a_macro_argument_may_be_a_bare_operator() {
    let body = r##"#define BITOP(a,b,op) ((a)[(b)/8] op 1<<((b)%8))
int span(unsigned char *byteset, const unsigned char *c) {
    int hit = 0;
    for (; *c && BITOP(byteset, *c, |=); c++) hit++;
    for (; *c && BITOP(byteset, *c, &); c++) hit--;
    return hit + APPLY(a, >>) + APPLY(a, >>=);
}
"##;
    both("operator_arg.c", body, &[r#""name":"span""#, r#"["BITOP",4"#, r#"["BITOP",5"#, r#"["APPLY",6"#]);
}

#[test]
fn an_abstract_pointer_declarator_is_not_an_operator_argument() {
    let body = r##"int run(void (*)(void), int (*)[4]);
void call(void *p) {
    ((void (*)(void))(unsigned long)p)();
}
"##;
    both("abstract_ptr.c", body, &[r#""name":"call""#]);
    let dir = std::env::temp_dir().join(format!("rg-macros-cmp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("abstract_ptr.c"), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--compare"])
        .env("RG_AUDIT", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let report = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(!report.contains("cst errors="), "unexpected CST errors:\n{report}");
}

#[test]
fn macro_wrapped_prototypes_and_split_inline_asm_parse_cleanly() {
    let body = r##"NORETURN(void *dln_load(const char *));
NOINLINE(struct ctx *current_ctx(void));

void flush_windows(void) {
    __asm__
#ifdef __GNUC__
    __volatile__
#endif
#if defined(__sparcv9)
    ("flushw" : : : "%o7")
#else
    ("ta 0x03")
#endif
    ;
}

void *dln_load(const char *file) {
    report_err(file);
    return NULL;
}
"##;
    both("proto_asm.c", body, &[r#""name":"flush_windows""#, r#""name":"dln_load""#, r#"["report_err",18"#]);
}

#[test]
fn compound_literal_assignment_and_inline_union_param_agree() {
    let body = r##"typedef struct { void *pc; void *iseq; void *stack_map; } frame_t;
const frame_t c_frame = (frame_t) {
    .pc = 0,
    .iseq = 0,
    .stack_map = NULL,
};

typedef union {
    int (*f00)(int);
    int (*fm1)(int, union { int *x; const int *y; } __attribute__((__transparent_union__)), int);
} __attribute__((__transparent_union__)) cfunc_type;

int use_frame(void) {
    return inspect(&c_frame);
}
"##;
    both("compound_union.c", body, &[r#"["a",2,["c_frame"]"#, r#""name":"use_frame""#, r#"["inspect",14"#]);
}
