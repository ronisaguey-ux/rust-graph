//! Go facts: what the line reader and the CST write for the same source, and
//! that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_go`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-go-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.go"), format!("package p\n{body}")).expect("the sample is written");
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

/// The CST reader is chosen for `body`, and both readers write `facts`. The
/// lines of `body` count from 2.
#[track_caller]
fn both(name: &str, body: &str, facts: &[&str]) {
    let audited = build(name, body, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, body, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
    }
}

#[test]
fn a_result_list_and_a_conversion_are_no_call() {
    let body = r#"var hook func(data []byte) (Key, error)
var hooks = Map{"a": func() (string, error) { return "", fail("x") }}
func f(s string) {
	b := ([]byte)(s)
	keep(b, func(n int) (int, error) { return more(n) })
}
"#;
    both("results", body, &[r#"["fail",3"#, r#"["keep",6"#, r#"["more",6"#]);
    let lines = build("results", body, Some("--lexer"));
    assert!(!lines.contains(r#"["",2"#) && !lines.contains(r#"["",3"#) && !lines.contains(r#"["",5"#), "{lines}");
}

#[test]
fn a_line_ends_a_statement_inside_a_closure() {
    let body = r#"func f() {
	mk := func(p *int) int {
		i := *p
		(*p)++
		return i
	}
	u.c = 1234.
	err := decode(mk)
}
"#;
    both("lines", body, &[r#"["decode",9"#, r#"["a",8,["u.c"],0"#, r#"["a",9,["err"]"#]);
    assert!(!build("lines", body, Some("--lexer")).contains(r#"["p",4"#));
}

#[test]
fn a_header_goes_on_behind_a_function_or_a_literal() {
    let body = r#"func f() error {
	if done := func() bool {
		return ready()
	}(); done {
		return first()
	}
	if err, done := func() (error, bool) {
		return second()
	}(); done {
		return err
	}
	if e, a := []string{"x"}, q[key("b")]; !equal(e, a) {
		third()
	}
	return last()
}
"#;
    both(
        "headers",
        body,
        &[
            r#"["a",3,["done"]"#,
            r#"["x",5,["n","done"]]"#,
            r#"["first",6"#,
            r#"["a",8,["err","done"]"#,
            r#"["a",13,["e","a"]"#,
            r#"["key",13"#,
            r#"["equal",13"#,
            r#"["third",14"#,
            r#"["last",16"#,
        ],
    );
}

#[test]
fn a_literal_of_functions_is_one_value() {
    let body = r#"var arches = map[string]func(g *gen){
	"386": gen386,
	"mips": func(g *gen) { mips(g, true) },
	"s390x": genS390X,
}
func all() []func() {
	return []func(){one(), two}
}
"#;
    both("functions", body, &[r#"["mips",4"#, r#"["one",8"#, r#""name":"all""#]);
}

#[test]
fn a_type_inside_a_value_calls_nothing() {
    let body = r#"var types = []pair{
	{struct{ x ([]int8) }{}, name("a")},
	{struct{ f func(a int8, b ([]int8)) }{}, name("b")},
}
func f() {
	tests := []test{{
		input: func() any {
			type (
				S1 struct{ x, X int }
				S  struct{ S1 }
			)
			return S{S1{1, 2}}
		},
	}}
	run(tests)
}
"#;
    both("types", body, &[r#"["name",3"#, r#"["name",4"#, r#"["run",16"#]);
    let lines = build("types", body, Some("--lexer"));
    assert!(!lines.contains(r#"["x",3"#) && !lines.contains(r#"["b",4"#) && !lines.contains(r#"["type",9"#), "{lines}");
}

#[test]
fn a_conversion_to_a_type_in_parentheses_is_no_call() {
    let body = r#"func f() {
	a = (chan int)(c)
	b = (interface{})(c)
	d = (<-chan [2]int)(nil)
	e = (func() T)(nil)
	g = (map[string]struct{ x int })(h(c))
	k = (*p.T)(c)
}
"#;
    both("conversions", body, &[r#"["h",7"#]);
    let lines = build("conversions", body, Some("--lexer"));
    for name in ["int", "interface", "T", "p.T", "string"] {
        assert!(!lines.contains(&format!(r#"["{name}","#)), "{name}: {lines}");
    }
}

#[test]
fn an_interface_in_a_value_calls_nothing() {
    let body = "func f() {\n\tg := interface{ m1(string) }.m1\n\tg(b)\n}\n";
    both("methods", body, &[r#"["a",3,["g"]"#, r#"["g",4"#]);
    assert!(!build("methods", body, Some("--lexer")).contains(r#"["m1",3"#));
}

#[test]
fn a_function_may_stand_on_one_line_or_below_its_word() {
    let body = r#"func
swap(x, y int) (u, v int) {
	return y, x
}
func f() {
	g := func() int { x = h(2); return 2 }
	k(g)
}
"#;
    both("lines_of_functions", body, &[r#""name":"swap""#, r#"["h",7"#, r#"["a",7,["x"]"#, r#"["k",8"#]);
}

#[test]
fn a_typed_constant_is_named_by_its_name() {
    let body = "const StrB TypeB = TypeB(a.StrA)\nvar StrC TypeB = TypeB(a.StrA)\n";
    both("constants", body, &[r#"["a",2,["StrB"]"#, r#"["a",3,["StrC"]"#, r#"["TypeB",2"#]);
}

#[test]
fn a_number_keeps_the_letters_behind_its_point() {
    let body = "var fs = []float64{0x1.fffp-3, 0x1.p4, 2., 0.i, 1.e3}\nvar g = at(1.)\nvar h = c\n";
    both("numbers", body, &[r#"["a",2,["fs"]"#, r#"["a",3,["g"]"#, r#"["at",3"#, r#"["a",4,["h"],["n","c"]"#]);
    let lines = build("numbers", body, Some("--lexer"));
    assert!(!lines.contains("fffp") && !lines.contains(r#"["n","p4"]"#) && !lines.contains(r#"["n","i"]"#), "{lines}");
}

#[test]
fn a_long_chain_keeps_every_operand() {
    let rows: String = (0..300).map(|row| format!("\t\"\\x{:02x}\" + // {row}\n", row % 256)).collect();
    let body = format!("const table = \"\" +\n{rows}\tlast\nvar sum = a*(b+c) - d(e)\n");
    both("chain", &body, &[r#"["n","last"]"#, r#"["d",304"#]);
}

#[test]
fn a_receiver_with_an_assertion_keeps_its_type() {
    let body = r#"func f() {
	field := core(deref(t)).(*types.Struct).Field(i)
	if field.Pkg() != nil {
		log("%s => %s", field)
	}
	edits = append(edits, Edit{Pos: loop.Init.(*ast.AssignStmt).Rhs[0].Pos()})
	or := t.UintFor().Methods["or"].Op()
	if !(or == nil) { log("(x) => (y", or) }
}
"#;
    both("receivers", body, &[r#"["core",3"#, r#"["deref",3"#, r#""types.Struct""#, r#""ast.AssignStmt""#, r#"["t.UintFor",8"#]);
}

#[test]
fn a_generic_receiver_is_named_by_its_type() {
    let body = "func (v *V[K, T]) Get(a int) T { return v.at(a) }\nfunc (V[K, T]) Put() { w() }\n";
    both("owners", body, &[r#""name":"Get","owner":"V""#, r#""name":"Put""#, r#"["self.at",2"#]);
}

#[test]
fn methods_take_type_parameters_and_literals_may_lack_a_type() {
    let body = r#"func (v *V[T]) Map[U any](f func(T) U) V[U] {
	w := apply[U](v, {1, 2})
	w = {"foo"}
	switch w {
	case {1}: ; ;
		return ~mask(w)
	}
}
"#;
    both("generics", body, &[r#""name":"Map","owner":"V""#, r#"["mask",7"#, r#"["a",4,["w"],["m",[0]]"#]);
}

#[test]
fn a_nested_empty_literal_keeps_its_merge_shape() {
    let body = "func f(req *Request) {\n\treq.MultipartForm.File[\"x\"] = {{}}\n}\n";
    both("nested_literal", body, &[r#"["a",3,["req.MultipartForm.File"],["m",[0]]"#]);
}

#[test]
fn multiline_var_and_assign_keep_trailing_rhs_on_later_line() {
    let body = r#"var first, second [2]int = func() [2]int {
	var out [2]int
	out[0] = 1
	return out
}(), [unsafe.Sizeof(func() {
	if flag := 1; flag > 0 {
		_ = flag
	}
})]int{0: 2}
func f() {
	a, b := func() int {
		return helper()
	}(), compute(first, second)
	use(a, b)
}
"#;
    both(
        "multiline_rhs",
        body,
        &[
            r#"["unsafe.Sizeof",6"#,
            r#"["helper",13"#,
            r#"["compute",14"#,
            r#"["use",15"#,
        ],
    );
}

#[test]
fn a_switch_case_guard_calls_are_read() {
    let body = r#"func Main(x int) {
	switch {
	case isWebhookRef(x):
	}
	switch x {
	case compareSVM(x):
	}
}
func isWebhookRef(x int) bool { return x > 0 }
func compareSVM(x int) bool { return x > 0 }
"#;
    both(
        "case_guards",
        body,
        &[r#"["isWebhookRef",4"#, r#"["compareSVM",7"#],
    );
}

#[test]
fn a_function_value_in_a_literal_or_assignment_is_a_reference() {
    let body = r#"func Main() {
	register(rankMemory)
	arr := []func(){rankMemory, rankPID}
	m := map[string]func(){key: rankOther}
	fn := rankBare
	_ = arr
	_ = m
	_ = fn
}
func register(f func()) {}
func rankMemory() {}
func rankPID() {}
func rankOther() {}
func rankBare() {}
"#;
    both(
        "function_values",
        body,
        &[
            r#"["register",3"#,
            r#"["rankMemory",3"#,
            r#"["rankPID",4"#,
            r#"["rankOther",5"#,
            r#"["rankBare",6"#,
        ],
    );
    for reader in ["--lexer", "--deep"] {
        let graph = build("function_values", body, Some(reader));
        assert!(!graph.contains(r#"["key",5"#), "{reader} records a literal key as a call:\n{graph}");
    }
}

#[test]
fn a_call_in_an_index_assignment_target_is_read() {
    let body = r#"var target = map[int]int{}
func Main(x int) {
	target[helper(x)] = other()
}
func helper(x int) int { return x }
func other() int { return 1 }
"#;
    both(
        "index_target",
        body,
        &[r#"["helper",4"#, r#"["other",4"#],
    );
    for reader in ["--lexer", "--deep"] {
        let graph = build("index_target", body, Some(reader));
        assert!(!graph.contains(r#"["target",4"#), "{reader} records the target as a call:\n{graph}");
    }
}

#[test]
fn a_call_value_in_a_map_literal_is_a_call() {
    let body = r#"func Main() {
	m := map[string]bool{"a": shouldHaveOrphanFinalizer(1), "b": other(2)}
	_ = m
}
func shouldHaveOrphanFinalizer(x int) bool { return true }
func other(x int) bool { return true }
"#;
    both(
        "map_call_values",
        body,
        &[r#"["shouldHaveOrphanFinalizer",3"#, r#"["other",3"#],
    );
}

#[test]
fn untyped_composite_literal_in_binary_and_paren_expressions() {
    let body = r#"func f(s [1]int, items [][1]int) {
	_ = s == {1}
	_ = {1} == s
	_ = ({1}) == s
	_ = append(items, {1})
}
"#;
    both("untyped_lit_expr", body, &[r#"["append",6"#]);
}

#[test]
fn go_local_bindings_in_generics_headers_closures_and_named_results() {
    let body = r#"func pick[T any](in, out T, val int, ref *int) (res T, err error) {
	var first, second int = 1, 2
	const c1, c2 = 3, 4
	var (
		buf   int
		extra int
		use   = func() {
			consume(buf, extra)
		}
	)
	use()
	for idx, limit := 0, val; idx < limit; idx++ {
		consume(idx, limit, first, second, c1, c2, buf, extra, ref)
	}
	switch v := any(in).(type) {
	case int:
		consume(v, out)
	}
	run(func() {
		consume(in, out, res, err, buf)
	})
	select {
	case msg := <-ch:
		consume(msg)
	}
	return res, err
}
func mkIface(x int) interface{} { return &x }
func mkChan(x int) <-chan struct{} {
	done := make(chan struct{})
	consume(done, x)
	return done
}
func consume(args ...any) {}
func run(f func())        {}
var ch chan int
"#;
    both("local_bindings", body, &[r#"["consume",14"#, r#"["run",20"#, r#"["consume",32"#]);
    let lexer = build("local_bindings", body, Some("--lexer"));
    let lexer_calls: String = lexer
        .lines()
        .filter_map(|line| line.split_once(r#""calls":["#).map(|(_, rest)| rest))
        .collect();
    for local in ["in", "out", "val", "ref", "res", "err", "first", "second", "c1", "c2", "buf", "extra", "idx", "limit", "v", "msg", "done"] {
        assert!(!lexer_calls.contains(&format!(r#"["{local}","#)), "lexer recorded local {local} as a call:\n{lexer_calls}");
    }
}

#[test]
fn go_value_refs_in_range_send_types_and_func_literals() {
    let body = r#"type Box[T any] struct{ fn func() }
type Item struct{}
type Res struct{}
var grid = [rows][cols]byte{}
var fns = []func(int) (Res, error){fnA}
var nodes map[*Item]*Item = map[*Item]*Item{}
func drive(ch chan func(), items []Item, idx int, x any) {
	for _, fn := range iterSeq {
		_ = fn
	}
	ch <- fnB
	box := Box[Item]{fn: fnC}
	_ = box
	_ = x.(Item).Run()
	_ = items[idx].Run()
	wrap(func() (ok bool, reason string) { return true, "" })
	mapper := func(xs []int) map[string][]int {
		for _, n := range xs {
			_ = n
		}
		return nil
	}
	gen := func(xs []int) Box[int] {
		return Box[int]{}
	}
	for _, f := range []func() int{
		func() int { return 1 },
	} {
		if err := check(f()); err != nil {
			consume(err)
		}
	}
	_ = mapper
	_ = gen
}
func scopeOrder() {
	if ok := check(shared); ok {
		consume(ok)
	}
	shared := 1
	consume(shared)
}
const rows, cols = 2, 2
var shared int
func iterSeq(yield func(int, func()) bool) {}
func fnA(int) (Res, error)                 { return Res{}, nil }
func fnB()                                 {}
func fnC()                                 {}
func wrap(func() (bool, string))           {}
func check(int) error                      { return nil }
func consume(any)                          {}
"#;
    both(
        "value_refs_parity",
        body,
        &[
            r#"["fnA",6"#,
            r#"["iterSeq",9"#,
            r#"["fnB",12"#,
            r#"["fnC",13"#,
            r#"["wrap",17"#,
            r#"["check",30"#,
            r#"["shared",38"#,
        ],
    );
    let lexer = build("value_refs_parity", body, Some("--lexer"));
    for non_call in ["rows", "cols", "Res", "Item", "reason", "xs", "err"] {
        assert!(!lexer.contains(&format!(r#"["{non_call}","#)), "lexer recorded {non_call} as a call:\n{lexer}");
    }
}
