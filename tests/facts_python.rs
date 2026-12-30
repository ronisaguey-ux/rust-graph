//! Python facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_python`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-python-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.py"), body).expect("the sample is written");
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

/// The CST reader is chosen for `body`, both readers write `facts`, and
/// neither writes one of `absent`.
#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    let audited = build(name, body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, body, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

/// The CST reader writes `facts` too, which the line reader does not look for.
#[track_caller]
fn tree(name: &str, body: &str, facts: &[&str]) {
    let graph = build(name, body, Some("--deep"));
    for fact in facts {
        assert!(graph.contains(fact), "no {fact} in:\n{graph}");
    }
}

#[test]
fn a_lambda_is_a_function_only_when_it_is_the_whole_value() {
    let body = "f = lambda a, b=one(): two(a)
g: Fn = lambda: three()
h, i = lambda: 1, 2
j = lambda: 0; k = four()
";
    let facts = [
        r#""id":"a.py:f""#, r#""id":"a.py:j""#, r#"["two",1"#, r#"["three",2"#, r#"["four",4"#,
    ];
    both("lambda", body, &facts, &[r#""id":"a.py:h""#, r#""id":"a.py:i""#]);
    tree("lambda", body, &[r#"["one",1"#]);
}

#[test]
fn a_with_item_binds_the_name_behind_as() {
    let body = "def run(p):
    with first(p) if p else second() as x, third(x) as y:
        go(x, y)
    with (
        fourth() as z,
        fifth(),
    ):
        stop(z)
    with sixth(): seventh(1)
";
    let facts = [
        r#"["first",2"#, r#"["second",2"#, r#"["go",3"#, r#"["fourth",5"#, r#"["stop",8"#, r#"["sixth",9"#,
        r#"["seventh",9"#,
    ];
    both("with", body, &facts, &[]);
    tree("with", body, &[r#"["third",2"#, r#"["fifth",6"#]);
}

#[test]
fn a_with_target_calls_are_facts() {
    let body = "def run(cm, f, targets):
    with cm() as list(targets.values())[0]:
        pass
    with cm() as item(f()).attr:
        pass
    with cm() as (first(f())[0], second(targets.values())[1]):
        pass
";
    tree(
        "with-target-calls",
        body,
        &[
            r#"["cm",2"#, r#"["list",2"#, r#"["targets.values",2"#, r#"["item",4"#, r#"["f",4"#,
            r#"["first",6"#, r#"["f",6"#, r#"["second",6"#, r#"["targets.values",6"#,
        ],
    );
}

#[test]
fn a_header_calls_from_where_the_function_is_defined() {
    let body = "def outer():
    def inner(a=default(), b: note(1) = 2) -> result():
        return a
    class C(base(), metaclass=meta()):
        pass
    match subject():
        case Point(x=1) if guard():
            hit()
    return inner
";
    let facts = [
        r#"["default",2"#, r#"["note",2"#, r#"["result",2"#, r#"["base",4"#, r#"["meta",4"#, r#"["subject",6"#, r#"["guard",7"#,
    ];
    both("header", body, &[r#"["hit",8"#], &[r#"["Point",7"#]);
    tree("header", body, &facts);
}

#[test]
fn a_statement_word_is_no_call() {
    let body = "def f(xs):
    assert(check(xs))
    del(xs[0])
    for x in(xs):
        if(x): use(x)
        while(more(x)): pass
    return(done(xs))
";
    let facts = [r#"["check",2"#, r#"["use",5"#, r#"["more",6"#, r#"["done",7"#];
    both("words", body, &facts, &[r#"["assert""#, r#"["del""#, r#"["in""#, r#"["if""#, r#"["while""#, r#"["return""#]);
}

#[test]
fn a_soft_keyword_is_a_name_where_no_suite_follows() {
    let body = "match = find()
case = 1
type = kind(case)
match(type)
match.group(1)
print(match)
";
    let facts = [r#"["find",1"#, r#"["kind",3"#, r#"["match",4"#, r#"["match.group",5"#, r#"["print",6"#];
    both("soft", body, &facts, &[]);
}

#[test]
fn adjacent_strings_keep_the_calls_of_every_piece() {
    let body = "x = (\"a\" f\"{one(1)}\"
     rf'{two(2)!r:>{width()}}' \"b\")
y = t\"{three()}\"
z = f\"\\N{BULLET} {four()}\"
";
    let facts = [r#"["one",1"#, r#"["two",2"#, r#"["width",2"#, r#"["three",3"#, r#"["four",4"#];
    both("strings", body, &facts, &[r#""BULLET""#]);
}

#[test]
fn a_call_of_a_value_is_named_by_what_is_called() {
    let body = "(a.b)(1)
(g(1).P)(2)
(c[0].d)(3)
f(1)(2)
(a or b)(4)
";
    let facts = [r#"["a.b",1"#, r#"["g",2"#, r#"[".P",2"#, r#"["c.d",3"#, r#"["f",4"#, r#"[".call",4"#, r#"[".call",5"#];
    both("applied", body, &facts, &[]);
}

#[test]
fn a_target_behind_a_call_is_its_member_alone() {
    let body = "async def f(db, k):
    (await db.get(k)).private = True
    make(k).name = 1
    (db.row).name = 2
";
    both("target", body, &[r#"[".private"]"#, r#"[".name"]"#, r#"["db.row.name"]"#], &["awaitdb"]);
    tree("target", body, &[r#"["db.get",2"#, r#"["make",3"#]);
}

#[test]
fn an_operator_ends_a_number_and_an_assignment() {
    let body = "x = [k*1. for k in range(3)]
y = 1.e5 + 1.j + 1..real
z = total(x, where=~mask(x))
w=~x
";
    let facts = [r#"["range",1"#, r#"["total",3"#, r#"["mask",3"#, r#"["w"]"#];
    both("operators", body, &facts, &[r#"[".for""#]);
}

#[test]
fn python_two_statements_are_read() {
    let body = "def f(code, names):
    print \"a\", show(names)
    exec code in names
    raise Error, \"text\", trace()
";
    both("two", body, &[r#"["show",2"#, r#"["trace",4"#], &[r#"["print""#, r#"["exec""#]);
}

#[test]
fn a_long_chain_of_operators_keeps_its_first_calls() {
    let calls: Vec<String> = (0..200).map(|n| format!("part_{n}()")).collect();
    let body = format!("table = tuple(\n    {}\n)\n", calls.join("\n    + "));
    both("chain", &body, &[r#"["part_0",2"#, r#"["part_199",201"#], &[]);
}
