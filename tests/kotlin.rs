//! Kotlin facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. The CST may know more about a value than the lexer does, never less.

use std::process::Command;

/// The symbols and flows one reader writes for `body`.
fn build(name: &str, body: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-kotlin-{}-{name}{reader}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.kt"), body).expect("the sample is written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{reader} ends with {}", out.status);
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    let kept: Vec<&str> = graph.lines().filter(|line| line.contains("\"id\":") || line.contains("\"events\":")).collect();
    kept.join("\n")
}

/// Checks `body` with every reader: what the record holds and what it does not.
#[track_caller]
fn check(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    let readers: &[&str] = if cfg!(all(feature = "deep", feature = "parser")) { &["--lexer", "--deep"] } else { &["--lexer"] };
    for reader in readers {
        let record = build(name, body, reader);
        for fact in facts {
            assert!(record.contains(fact), "{reader}: no {fact} in:\n{record}");
        }
        for fact in absent {
            assert!(!record.contains(fact), "{reader}: {fact} in:\n{record}");
        }
    }
}

#[test]
fn a_property_binds_its_name_to_its_initialiser() {
    let body = r##"class Shop(val db: Db) {
    private val rows: Map<String, List<Row>>? = db.load(1)
    val lazyRows by lazy { read(2) }
    var total = 0
    val Order.price: Int get() = sum(3)
    val handler: (Order) -> Unit = pick(4)
    val nothing: Row
}

fun split(pair: Pair<Int, Int>) {
    val (left, right: Int) = halve(5)
    val made: Row? = make(6) ?: return
}
"##;
    let facts = [
        r#"["rows"],["c","#, r#"["total"],0"#, r#"["handler"],["c","#, r#"["left","right"],["c","#, r#"["made"],["#,
        r#"["db.load",2"#, r#"["read",3"#, r#"["sum",5"#, r#"["pick",6"#, r#"["halve",11"#, r#"["make",12"#,
    ];
    check("bind", body, &facts, &[r#"["String"]"#, r#"["Int"]"#, r#"["Order"]"#]);
}

#[test]
fn a_call_with_a_block_declares_no_function() {
    let body = r##"fun page() {
    tasks.register("x") {
        with(target) { go(1) }
        repeat(3) { step ->
            run(step)
        }
    }
}
"##;
    let facts = [r#""name":"page""#, r#"["tasks.register",2"#, r#"["with",3"#, r#"["go",3"#, r#"["repeat",4"#, r#"["run",5"#];
    check("block", body, &facts, &[r#""name":"tasks.register""#, r#""name":"register""#, r#""name":"with""#, r#""name":"repeat""#]);
}

#[test]
fn a_step_behind_a_lambda_is_called_on_the_call() {
    let body = "val a = load(1).map { fit(it) }.first(2)\n";
    check("chain", body, &[r#"["load",1"#, r#"[".map",1"#, r#"["fit",1"#, r#"[".first",1"#, r#"["a",1,["a"],["c","#], &[]);
    let long = format!("val a = load(1){}\n", ".map { fit(it) }".repeat(1000));
    let record = build("long", &long, "--lexer");
    assert_eq!(record.matches("[\".map\",1").count(), 1000);
}

#[test]
fn a_block_that_is_a_value_keeps_what_it_reads_and_calls() {
    let body = r##"val a = setup {
    if (open(1)) { shut(2) }
    while (more(3)) { step(4) }
    path += extra
    val inner = made(5)
    fun helper(x: Int) { aid(6) }
    try { risk(7) } catch (e: Failure) { mend(8) }
}
val log: Logger = object : Logger by Factory.get("x") {}
val sum = run { one() } shouldBe list(9)
"##;
    let facts = [
        r#"["open",2"#, r#"["shut",2"#, r#"["more",3"#, r#"["step",3"#, r#"["n","extra"]"#, r#"["made",5"#, r#"["aid",6"#,
        r#"["risk",7"#, r#"["mend",7"#, r#"["Factory.get",9"#, r#"["log"],["m","#, r#"["list",10"#, r#"["n","shouldBe"]"#,
    ];
    check("value", body, &facts, &[r#"["while","#, r#"["if","#, r#"["catch","#]);
}

#[test]
fn an_annotation_is_a_call_beside_the_value_it_marks() {
    let body = r##"@Os(on = 1)
fun f(names: List<Any>) = names.map {
    @Keep("x") (it as Row<Int>).size
}

fun g() = list.map { return@map (it) }
"##;
    check("annotation", body, &[r#"["Os",1"#, r#"["Keep",3"#, r#""names"#], &[r#"["map",6"#]);
}

#[test]
fn a_raw_string_ends_with_the_last_of_its_quotes() {
    let body = "val a = \"\"\"src=\"x\"\"\"\"\nval b = next(1)\nval c = \"\"\"C:\\dir\\\"\"\"\nval d = last(2)\n";
    check("raw", body, &[r#"["next",2"#, r#"["last",4"#], &[]);
}
