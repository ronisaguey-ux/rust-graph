//! Shapes both readers must agree on, or the file falls back to the lexer:
//! macros that take part in a C declaration, names that are control words in
//! another language, a PHP call of a value in brackets, and shell words.
//!
//! Every case is a file of its own. The build must read all of them from the
//! syntax tree, and the guard must find nothing missing.

#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// Builds the files in one directory and returns the summary and the losses.
fn build(name: &str, files: &[(&str, &str)]) -> (String, String) {
    let dir = std::env::temp_dir().join(format!("rg-macro-shapes-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, source) in files {
        std::fs::write(dir.join(file), source).expect("the case is written");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .env("RG_AUDIT", "1")
        .env("RG_LOSSES", "1")
        .output()
        .expect("the binary runs");
    let _ = std::fs::remove_dir_all(&dir);
    let errors = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{errors}");
    (String::from_utf8(out.stdout).expect("UTF-8 output"), errors)
}

#[track_caller]
fn no_loss(name: &str, files: &[(&str, &str)]) -> String {
    let (graph, errors) = build(name, files);
    assert!(!errors.contains("loss\t"), "{errors}");
    assert!(graph.contains(r#""fallbacks":0"#), "{errors}");
    assert!(graph.contains(&format!(r#""deep":{}"#, files.len())), "{errors}");
    graph
}

#[test]
fn a_php_value_in_brackets_is_called() {
    no_loss("php", &[
        ("static.php", "<?php\nclass Store {\n    public function run($e, $key) {\n        return (static::$handler)($e, $key);\n    }\n}\n"),
        ("values.php", "<?php\nfunction f($g, $h) {\n    $x = ($g ?: $h)($h);\n    ($this->run)($h);\n    ($g->run)($h);\n    return (new A($g))($h);\n}\n"),
    ]);
}

#[test]
fn a_macro_may_be_part_of_a_declaration() {
    no_loss("macros", &[
        ("one_line.hpp", "class A;\nLIB_API(const char *) name(void);\nLIB_API(node *) next(node *from);\n"),
        ("two_lines.hpp", "class A;\nLIB_API(int)\nfind(const Map map, int x);\n"),
        ("members.c", "struct table {\n\tint *sizes[] COUNTED(n);\n\tALIGNED(8) node_t first;\n\tint size; int used;\n\tresult_t (STDCALL *add)(node *next, id_t id);\n};\n"),
        ("block.hpp", "class A;\nstruct state {\n   ALIGN_MEMBER(64, unsigned char secret[SECRET_SIZE]);\n   hash_t size;\n};\n"),
        ("lines.cpp", "void Limit::set(int limit)\n{\n    OPTIONAL\n    LONG(limit)\n    run(limit);\n}\n"),
        ("strings.c", "void f(state *s) {\n  fail(s->owner, \"missing \"QUOTE(\"[\")\" after \"\nQUOTE(\"%%f\")\" in pattern\");\n}\n"),
        ("tables.cpp", "class A;\nconst row TABLE(rows)[] = {\n  { 69, 0, 2 },\n  { 70, ONE, 2 },\n};\nstatic int one[2] = {1, 2}, two[2] = {three, 4};\n"),
    ]);
}

#[test]
fn a_macro_may_name_a_struct() {
    let graph = no_loss("tags", &[
        ("plain.h", "struct TAG(One) {\n  int a;\n};\n"),
        ("typedef.h", "typedef struct TAG(Two) {\n  int a;\n} TAG(Two);\n"),
        // A function that returns a struct has two names before its brackets.
        ("function.c", "struct node *TAG(int a) {\n  return find(a);\n}\nstruct node make(int a) {\n  return build(a);\n}\n"),
    ]);
    assert!(graph.contains("make"), "{graph}");
}

#[test]
fn a_cast_before_brackets_is_read_by_both() {
    no_loss("casts", &[
        ("casts.cpp", "void A::f(void *p)\n{\n    top = (frame *)((char *)p + size);\n    x = (void *) (uintptr_t) p;\n}\n"),
        ("casts.c", "int f(void *p) {\n  frame *top;\n  top = (frame *)((char *)p + data->size);\n  x = (void *) (uintptr_t) p;\n  return 1;\n}\n"),
        ("pointer.cpp", "void A::f()\n{\n    int (*step)(int, node *next);\n    done(next);\n}\n"),
        ("member.cpp", "void A::h(void)\n{\n\tthis->it = new Iterator(3);\n\tthat->it = new Iterator(&c, 0);\n}\n"),
    ]);
}

#[test]
fn control_words_of_other_languages_are_names_in_c() {
    let body = "(int a, int b)\n{\n  if (a == b) goto end;\n  if (a >= b) for (;;) step(a);\n  switch (a)\n    {\n    case ONE:\n    if (a >= b)\n      a = mark->last = b + 2;\n    }\nend:\n  return a;\n}\n";
    let source: String = ["match", "with", "loop", "select", "when", "until"].iter().map(|name| format!("static int\n{name}{body}")).collect();
    let graph = no_loss("words", &[("words.c", &source), ("words.cpp", &format!("class A;\n{source}"))]);
    for name in ["match", "with", "loop", "select", "when", "until"] {
        assert!(graph.contains(&format!("words.c:{name}")) || graph.contains(&format!("\"{name}\"")), "{name} is no symbol: {graph}");
    }
}

#[test]
fn every_condition_of_nested_ifs_is_read() {
    let source = "int f(item *m, int text) {\n  if (m->type != NAME)\n  if ((IS_TEXT(m->type) &&\n#define BOTH (ONE | TWO)\n      ((text && (m->flags & BOTH) == ONE) ||\n       (!text && (m->flags & BOTH) == TWO))) ||\n      (m->flag & mode) != mode) {\n    skip(m);\n  }\n  if (text) while (m->next) { step(m); }\n  return 1;\n}\n";
    no_loss("nested", &[("nested.c", source), ("nested.cpp", &format!("class A;\n{source}"))]);
}

#[test]
fn shell_arrays_and_positional_parameters_are_words() {
    let graph = no_loss("shell", &[
        ("array.sh", "#!/bin/sh\nPARTS=(core css dom encoding)\nPARTS+=(html one)\necho one\n"),
        ("call.sh", "f() {\n  bash $0 $target `expr $depth - 1` $bits again\n  bash $1 $(expr $depth - 1)\n}\n"),
    ]);
    assert!(graph.contains("array.sh"), "{graph}");
}

#[test]
fn a_header_keeps_its_own_language() {
    no_loss("headers", &[
        // `+ (` goes on with an expression; it opens no method.
        ("sum.h", "#define SIZE(x) \\\n  ((x) \\\n+ (4))\nint size(int x);\n"),
        ("using.h", "using lib::text;\nint length(const text& from);\n"),
    ]);
}
