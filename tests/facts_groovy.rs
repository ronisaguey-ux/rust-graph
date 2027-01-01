//! Groovy facts: what the line reader and the CST write for the same
//! source, and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_groovy`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-groovy-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.groovy"), body).expect("the sample is written");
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
fn a_command_is_a_call_and_code_in_a_string_runs() {
    let body = "def name = 'a.txt'
println \"read ${load(name)} $name.size\"
copy from: name, into: [k: 1, (key): 2]
send mail to boss
";
    let facts = [
        r#"["x",2,["c",0,0,[["m",[["c",1,0,[["n","name"]]],["n","name.size"]]]]]]"#,
        r#"["x",3,["c",2,0,[["k","from",["n","name"]],["k","into",0]]]]"#,
        r#"["x",4,["c",4,["c",3,0,[["n","mail"]]],[["n","boss"]]]]"#,
        r#"["send",4,null,null,0],[".to",4,null,null,0]"#,
    ];
    both("command", body, &facts, &[r#"a.groovy:name""#, "txt"]);
}

#[test]
fn a_closure_runs_in_its_method_on_what_that_is_called_on() {
    let body = "def total(items) {
    items.findAll { it.ok }.each { item, i ->
        def cost = item.cost()
        add cost
    }
    items.collect { return price(it) }
}
";
    let facts = [
        r#"["a",2,["it"],["n","items"],0],["b"],["a",2,["item","i"],["n","items"],0],["a",3,["cost"],["c",2,["n","item"],[]],0],["j"]"#,
        r#"["r",6,["c",4,["n","items"],[["c",5,0,[["n","it"]]]]]]]"#,
    ];
    both("closure", body, &facts, &["<anonymous>", r#"["r",2"#]);
}

#[test]
fn a_call_finds_the_method_of_a_field_and_of_its_class() {
    let body = "class Shop extends Base {
    private final Till till = new Till()
    static final List<String> NAMES = names()
    Shop(int size) { super(size) }
    static List<String> names() { ['a'] }
    void open(String key = keys()) { this.till.start(key) }
    def 'opens at nine'() {
        expect: open('k') == null
    }
}
class Till { def start(k) { k } }
";
    let facts = [
        r#"["names",3,"a.groovy:Shop.names",null,0]"#,
        r#""a.groovy:Shop.Shop","events":[["x",4,["c",0,0,[["n","size"]]]]]"#,
        r#"["a",6,["key"],["c",0,0,[]],1],["x",6,["c",1,["n","self.till"],[["n","key"]]]]"#,
        r#"["self.till.start",6,"a.groovy:Till.start",null,0]"#,
        r#""a.groovy:Shop.opens at nine","events":[["r",8,["c",0,0,[0]]]]"#,
        r#""a.groovy:Till.start","events":[["r",11,["n","k"]]]"#,
    ];
    both("class", body, &facts, &[r#""Shop.till""#, r#"["r",6"#]);
}

#[test]
fn a_build_script_declares_closures_and_tasks() {
    let body = "import a.b.D as E
import static a.b.F.make
import a.c.*
plugins { id 'java' version '1.0' }
task build(type: C, dependsOn: [clean]) { doLast { make(E) } }
def twice = { it * 2 }
ext.half = { n -> n / 2 }
twice(half(4))
";
    let facts = [
        r#""module":"a.b.D","name":"","alias":"E","star":false"#,
        r#""module":"a.b.F.make","name":"","alias":"make","star":false"#,
        r#""module":"a.c","name":"","alias":"","star":true"#,
        r#"["c",3,0,[["k","type",["n","C"]],["k","dependsOn",["n","clean"]],["c",4,0,[["c",5,0,[["n","E"]]]]]]]"#,
        r#"["twice",8,"a.groovy:twice",null,0],["half",8,"a.groovy:half",null,0]"#,
        r#""a.groovy:half","events":[["r",7,["n","n"]]]"#,
    ];
    both("script", body, &facts, &[r#"["build",5"#]);
}

#[test]
fn a_statement_is_read_by_its_shape() {
    let body = "def pick(x) {
    switch (x) {
        case 1: return one()
        case [2, 3]: two(); break
        default: other(x)
    }
    try (def f = open(x)) { f.read() } catch (IOException | Bad e) { log e } finally { close() }
    for (int i = 0; i < 3; i++) step(i)
    def v = x in list() ? (String) x : x as Integer
    new Runnable() { void run() { go(v) } }
}
";
    let facts = [
        r#"["b"],["r",3,["c",0,0,[]]],["e"],["x",4,["c",1,0,[]]],["e"],["f"],["x",5,["c",2,0,[["n","x"]]]],["j"]"#,
        r#"["a",7,["f"],["c",3,0,[["n","x"]]],0],["b"],["x",7,["c",4,["n","f"],[]]],["e"],["a",7,["e"],0,0]"#,
        r#"["a",9,["v"],["m",[["n","x"],["c",8,0,[]]]],0]"#,
        r#""a.groovy:<anonymous>@10.run","events":[["x",10,["c",0,0,[["n","v"]]]]]"#,
    ];
    both("statements", body, &facts, &["Integer", "IOException"]);
}

#[test]
fn typed_reassignment_and_default_param_keep_their_types() {
    let body = "class Runner {
    def field
    Base typed
    Runner() {
        this.field = new Helper()
        typed = new Sub()
    }
    def use(Helper param = null) {
        def local
        local = new Helper()
        local.ping()
        this.field.ping()
        param.ping()
        typed.handle()
    }
}
class Base { void handle() {} }
class Sub extends Base { void handle() {} }
class Helper { void ping() {} }
";
    let facts = [
        r#"["local.ping",11,"a.groovy:Helper.ping",null,0]"#,
        r#"["self.field.ping",12,"a.groovy:Helper.ping",null,0]"#,
        r#"["param.ping",13,"a.groovy:Helper.ping",null,0]"#,
        r#"["typed.handle",14,"a.groovy:Base.handle",null,0]"#,
    ];
    both("typed_assign", body, &facts, &[]);
}

#[test]
fn groovy_typed_variable_resolves_cross_file_without_explicit_import() {
    let folder = format!("rg-groovy-xfile-{}", std::process::id());
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(
        dir.join("Helper.groovy"),
        "class Helper {\n    void work() {}\n}\n",
    )
    .expect("helper written");
    std::fs::write(
        dir.join("Caller.groovy"),
        "class Caller {\n    void run(Helper helper) {\n        helper.work()\n    }\n}\n",
    )
    .expect("caller written");
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .env("RG_AUDIT", "1")
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    assert!(
        graph.contains(r#""callee":"Helper.groovy:Helper.work""#),
        "expected cross-file typed-variable edge to Helper.work:\n{graph}"
    );
    assert!(
        graph.contains(r#""strategy":"typed-variable""#),
        "expected typed-variable strategy:\n{graph}"
    );
}

#[test]
fn casts_spock_mocks_and_field_symmetry_resolve_calls() {
    let body = "class Helper {
    void work() {}
}
class Service {
    def bareField
    def thisField
    Service() {
        this.bareField = new Helper()
        thisField = new Helper()
    }
    void run(obj) {
        def fromAs = obj as Helper
        def fromCast = (Helper) obj
        def mocked = Mock(Helper)
        def stubbed = Stub(Helper) { work() >> null }
        def spied = Spy(type: Helper)
        fromAs.work()
        fromCast.work()
        mocked.work()
        stubbed.work()
        spied.work()
        bareField.work()
        this.thisField.work()
        ((Helper) obj).work()
        (obj as Helper).work()
        def action = { obj } as Runnable
    }
}
";
    let facts = [
        r#"["fromAs.work",17,"a.groovy:Helper.work",null,0]"#,
        r#"["fromCast.work",18,"a.groovy:Helper.work",null,0]"#,
        r#"["mocked.work",19,"a.groovy:Helper.work",null,0]"#,
        r#"["stubbed.work",20,"a.groovy:Helper.work",null,0]"#,
        r#"["spied.work",21,"a.groovy:Helper.work",null,0]"#,
        r#"["bareField.work",22,"a.groovy:Helper.work",null,0]"#,
        r#"["self.thisField.work",23,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",24,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",25,"a.groovy:Helper.work",null,0]"#,
        r#""id":"a.groovy:action""#,
    ];
    both("casts_mocks_fields", body, &facts, &[]);
}

#[test]
fn method_return_types_anonymous_classes_and_chained_receivers_resolve_calls() {
    let body = "class Helper {
    void work() {}
}
class Other {
    void work() {}
}
class Service {
    def fieldFromHelper = makeLater()
    void run() {
        def fromMethod = makeLater()
        def fromThis = this.makeLater()
        def anon = new Helper() { void extra() {} }
        def ambig = overloaded()
        fromMethod.work()
        fromThis.work()
        fieldFromHelper.work()
        this.fieldFromHelper.work()
        anon.work()
        makeLater().work()
        new Helper().work()
        Mock(Helper).work()
        (new Helper() { void extra() {} }).work()
        fromMethod.with { it.work() }
        fromMethod.tap { it.work() }
        ambig.work()
    }
    Helper makeLater() { new Helper() }
    Helper overloaded() { new Helper() }
    Other overloaded(int n) { new Other() }
}
";
    let facts = [
        r#"["fromMethod.work",14,"a.groovy:Helper.work",null,0]"#,
        r#"["fromThis.work",15,"a.groovy:Helper.work",null,0]"#,
        r#"["fieldFromHelper.work",16,"a.groovy:Helper.work",null,0]"#,
        r#"["self.fieldFromHelper.work",17,"a.groovy:Helper.work",null,0]"#,
        r#"["anon.work",18,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",19,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",20,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",21,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",22,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",23,"a.groovy:Helper.work",null,0]"#,
        r#"["Helper.work",24,"a.groovy:Helper.work",null,0]"#,
        r#"["ambig.work",25,null,null,0]"#,
    ];
    both("return_types_and_chains", body, &facts, &[]);
}
