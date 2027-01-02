//! Java facts: what the line reader and the CST write for the same source, and
//! that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_java`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-java-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("A.java"), body).expect("the sample is written");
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

#[test]
fn an_enum_constant_is_no_method() {
    let body = r#"enum Shape {
    ROUND(area(1)) {
        int sides() { return none(); }
    },
    FLAT;
    static int area(int n) { return n; }
}
"#;
    both("enum", body, &[r#"["area",2"#, r#""id":"A.java:Shape.sides""#, r#"["none",3"#], &[r#""name":"ROUND""#, r#""name":"FLAT""#]);
}

#[test]
fn an_arrow_arm_opens_a_block_or_holds_a_value() {
    let body = r#"class A {
    int f(Object o) {
        switch (o) {
            case Pair(_, var b) -> {
                go(b);
            }
            case null -> stop();
            default -> { rest(); }
        }
        return o instanceof Pair(var x, Box(var y)) ? pick(x, y) : 0;
    }
}
"#;
    let facts = [r#"["go",5"#, r#"["stop",7"#, r#"["rest",8"#, r#"["pick",10"#];
    both("arms", body, &facts, &[r#"["Pair",4"#, r#"["Pair",10"#, r#"["Box",10"#]);
}

#[test]
fn a_label_and_a_nested_header_leave_the_statement_whole() {
    let body = r#"class A {
    void f(R[] rows) {
        outer:
        for (R row : rows) inner: for (C cell : row.cells())
            if (cell.empty()) break outer;
        if (ready) try (In in = open(path); lock) {
            read(in);
        }
        if (busy) synchronized (lock) { hold(); }
    }
}
"#;
    let facts = [
        r#"["a",4,["row"]"#,
        r#"["a",4,["cell"]"#,
        r#"["row.cells",4"#,
        r#"["cell.empty",5"#,
        r#"["a",6,["in"]"#,
        r#"["read",7"#,
        r#"["hold",9"#,
    ];
    both("headers", body, &facts, &[r#"["try",6"#, r#"["synchronized",9"#, r#"["n","inner"]"#]);
}

#[test]
fn a_loop_binds_its_name_across_the_colon() {
    let body = r#"class A {
    void f() {
        for (V v : List.of(a, b)) v.go();
        for (int i = x ? 1 : 2; i < n; i++) { use(i); }
    }
}
"#;
    both("loops", body, &[r#"["a",3,["v"]"#, r#"["List.of",3"#, r#"["v.go",3"#, r#"["use",4"#], &[r#"["a",3,["List"#]);
}

#[test]
fn an_anonymous_class_declares_its_methods_only() {
    let body = r#"class A {
    Runnable f() { return new Runnable() {
        @Override public void run() { requires(); }
        public void print(String s) { put(s); }
        public boolean defined(Object o) { return has(o); }
    }; }
}
"#;
    let facts = [r#""name":"run""#, r#""name":"print""#, r#""name":"defined""#, r#"["put",4"#, r#"["has",5"#];
    both("anonymous", body, &facts, &[r#""name":"Runnable""#]);
}

#[test]
fn a_cast_and_a_type_argument_are_no_call() {
    let body = r#"class A {
    void f(long x) {
        byte b = (byte) (x >> 8);
        ((Box) held).size = (int) (x);
        xs.<String>get(0);
        map(Util::<String>name);
        x >>>= 2;
    }
}
"#;
    let absent = [r#"["byte""#, r#"["int""#, r#"["call""#, r#"["",3"#, r#"["",4"#];
    both("casts", body, &[r#"["xs.get",5"#, r#"["map",6"#, r#"["a",7,["x"]"#], &absent);
}

#[test]
fn an_annotation_and_a_block_body_leave_the_value_around_them() {
    let body = r#"class A {
    void f() {
        go((@Mark(level = 2) String s) -> s.trim());
        run(() -> {
            step();
        });
        double d = 0x1.8p-1, e = scale(2);
    }
}
"#;
    both("annotated", body, &[r#"["go",3"#, r#"["s.trim",3"#, r#"["run",4"#, r#"["step",5"#, r#"["scale",7"#], &[r#"["p""#]);
}

#[test]
fn a_comment_and_a_string_declare_nothing() {
    let body = r#"/** This class must hold; see {@link B#go(int)}. */
class A {
    // a class named after the call go(1)
    String s = "class B { void go() { } }";
}
"#;
    both("comments", body, &[r#""id":"A.java:A""#], &[r#""name":"must""#, r#""name":"B""#, r#"["go""#, r#""name":"named""#]);
}

#[test]
fn a_statement_has_a_row_of_its_own_among_like_neighbours() {
    let body = r#"class A {
    void text() {
        List buffer = new ArrayList();
        if (this.years != 0) buffer.add(this.years + " years");
        if (this.months != 0) buffer.add(this.months + " months");
        if (this.days != 0) buffer.add(this.days + " days");
    }
}
"#;
    both("neighbours", body, &[r#"["buffer.add",4"#, r#"["buffer.add",6"#], &[]);
}

#[test]
fn a_chain_behind_an_anonymous_class_is_a_statement_of_its_own() {
    let body = r#"class A {
    Iterator f() {
        Iterator v = x -> new Source() {
            public int size() { return 1; }
        }.iterator();
        v = new Source() {
            public int size() { return 2; }
        }.next();
        return new Source() {
            public int size() { return 3; }
        }.last(mark());
    }
}
"#;
    let facts = [r#"["x",5"#, r#"["a",6,["v"]"#, r#"["x",8"#, r#"["r",9"#, r#"["x",11"#, r#"["mark",11"#];
    both("chain", body, &facts, &[r#"["v","Source"]"#]);
}

#[test]
fn a_keyword_inside_a_value_is_no_call() {
    let body = r#"class A {
    void f() {
        Runnable r = () -> {
            int seen = read();
            synchronized (lock) { step(seen); }
            do { step(1); } while (more());
        };
        do {
            step(2);
        } while (next != null);
    }
}
"#;
    both("keywords", body, &[r#"["step",5"#, r#"["more",6"#, r#"["x",10"#], &[r#"["synchronized""#, r#"["while""#]);
}

#[test]
fn repeated_identical_calls_on_one_line_keep_their_rows() {
    let body = r#"class A {
    void f() {
        tick(); tick();
        run(() -> { step(); });
        consume(make(1), make(2));
    }
}
"#;
    let audited = build("repeated", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "repeated falls back:\n{audited}");
    let deep = build("repeated", body, Some("--deep"));
    assert_eq!(deep.matches(r#"["tick",3"#).count(), 2, "two calls on line 3:\n{deep}");
    assert_eq!(deep.matches(r#"["step",4"#).count(), 1, "lambda body call once:\n{deep}");
    assert_eq!(deep.matches(r#"["make",5"#).count(), 2, "two nested calls on line 5:\n{deep}");
}

#[test]
fn throw_assert_and_yield_omit_leading_keyword_name() {
    let body = r#"class A {
    int f(int x, boolean ok) {
        assert ok : "bad";
        if (x < 0) throw new IllegalArgumentException("neg");
        return switch (x) {
            case 1 -> { yield x + 1; }
            default -> 0;
        };
    }
}
"#;
    let audited = build("kw_strip", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "kw_strip falls back:\n{audited}");
    let deep = build("kw_strip", body, Some("--deep"));
    assert!(deep.contains(r#"["x",3,["m",[["n","ok"],0]]]"#), "assert omits keyword:\n{deep}");
    assert!(deep.contains(r#"["x",4,["c",0,0,[0]]]"#), "throw omits keyword:\n{deep}");
    assert!(deep.contains(r#"["x",6,["n","x"]]"#), "yield omits keyword:\n{deep}");
    assert!(!deep.contains(r#"["n","throw"]"#), "no bogus throw name:\n{deep}");
    assert!(!deep.contains(r#"["n","assert"]"#), "no bogus assert name:\n{deep}");
}

#[test]
fn pure_dotted_paths_and_this_emit_single_name() {
    let body = r#"class A {
    int value;
    void f(Object o) {
        use(this.value);
        use(Logger.Level.DEBUG);
        use(Outer.this.value);
        use(this::f);
        use(((Box) o).size);
    }
}
"#;
    let audited = build("pure_dotted", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "pure_dotted falls back:\n{audited}");
    let deep = build("pure_dotted", body, Some("--deep"));
    assert!(deep.contains(r#"["c",0,0,[["n","self.value"]]]"#), "this.value is a single name:\n{deep}");
    assert!(deep.contains(r#"["n","Logger.Level.DEBUG"]"#), "3-level dotted path present:\n{deep}");
    assert!(!deep.contains(r#"["m",[["n","self.value"]"#), "no triple merge for this.value:\n{deep}");
    assert!(!deep.contains(r#"["m",[["n","Logger.Level.DEBUG"]"#), "no triple merge for Logger.Level.DEBUG:\n{deep}");
    assert!(!deep.contains(r#"["m",[["n","Outer.this.value"]"#), "no triple merge for Outer.this.value:\n{deep}");
    assert!(!deep.contains(r#"["m",[["n","self.f"]"#), "no triple merge for this::f:\n{deep}");
    assert!(deep.contains(r#"["n","Box"]"#), "cast receiver still keeps cast type:\n{deep}");
}

#[test]
fn arguments_and_lambda_locals_emit_no_bogus_calls() {
    let body = r#"import java.util.*;
class A {
    int field;
    void f(Map<String, Set<String>> map, String pn, String obj) {
        map.compute(pn, (_, values) -> {
            var targets = new HashSet<String>();
            for (var x : targets) {
                System.out.println(x);
            }
            return targets;
        });
        sink(field, obj.length, new HashSet<String>());
    }
}
"#;
    let audited = build("no_bogus_arg_calls", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "no_bogus_arg_calls falls back:\n{audited}");
    let deep = build("no_bogus_arg_calls", body, Some("--deep"));
    let calls_start = deep
        .rfind(r#""calls":["#)
        .expect("missing calls array for A.f");
    let calls = &deep[calls_start..];
    for want in [
        r#"["map.compute",5"#,
        r#"["HashSet",6"#,
        r#"["System.out.println",8"#,
        r#"["sink",12"#,
        r#"["HashSet",12"#,
        r#"["field",12,"A.java:A.field""#,
    ] {
        assert!(calls.contains(want), "missing real call {want}:\n{calls}");
    }
    for bogus in [
        r#"["pn",5"#,
        r#"["_",5"#,
        r#"["values",5"#,
        r#"["var",6"#,
        r#"["targets",6"#,
        r#"["String",6"#,
        r#"["var",7"#,
        r#"["x",7"#,
        r#"["obj",12"#,
        r#"["length",12"#,
        r#"["String",12"#,
    ] {
        assert!(!calls.contains(bogus), "bogus value-ref call {bogus} emitted:\n{calls}");
    }
}

#[test]
fn method_references_keep_callable_without_bare_type_calls() {
    let body = r#"import java.util.*;
class A {
    String handle(String s) { return s; }
    void f(List<String> list) {
        list.stream().map(String::trim).map(this::handle).map(Util::<String>name);
    }
}
"#;
    let audited = build("method_refs", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "method_refs falls back:\n{audited}");
    let deep = build("method_refs", body, Some("--deep"));
    for want in [r#"["trim",5"#, r#"["handle",5"#, r#"["name",5"#] {
        assert!(deep.contains(want), "missing method reference call {want}:\n{deep}");
    }
    for bogus in [r#"["String",5"#, r#"["Util",5"#] {
        assert!(!deep.contains(bogus), "bogus bare type call {bogus} emitted:\n{deep}");
    }
}

#[test]
fn complex_generic_declarator_targets_stop_at_equals() {
    let body = r#"import java.util.*;
class A {
    void f(int c, int d) {
        Map<Class<?>, List<String>> first = new HashMap<>(), second = make();
        int a, b = compute(c, d);
    }
}
"#;
    let audited = build("generic_targets", body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "generic_targets falls back:\n{audited}");
    let deep = build("generic_targets", body, Some("--deep"));
    assert!(deep.contains(r#"["a",4,["first"]"#), "generic target should be first:\n{deep}");
    assert!(deep.contains(r#"["a",5,["a","b"]"#), "multi declarator targets should be a,b:\n{deep}");
}
