//! Swift facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_swift`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of one file, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, body: &str, reader: Option<&str>) -> String {
    let folder = format!("rg-swift-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join("a.swift"), body).expect("the sample is written");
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
fn a_type_owns_its_members_and_their_bodies() {
    let body = r#"import Foundation
import struct Darwin.stat
@MainActor
public final class Shop<Item: Sellable>: Base, Named where Item: Hashable {
    private let till = Till()
    static var names: [String] { load("names") }
    var open: Bool { get async throws { try await ask(till) } }
    var size = 0 { didSet { log(oldValue) } }
    init?(size: Int) { guard size > 0 else { return nil } }
    func sell(_ item: Item, to buyer: Buyer = guest()) -> Int { self.till.add(item) }
    subscript(index: Int) -> Item { items[index] }
    static func == (a: Shop, b: Shop) -> Bool { same(a, b) }
}
final class Till { func add(_ x: Any) -> Int { 1 } }
"#;
    let facts = [
        r#""module":"Foundation""#,
        r#""module":"Darwin.stat","name":"","alias":"stat""#,
        r#""bases":["Base","Named"],"visibility":"public""#,
        r#""a.swift:Shop.names","events":[["r",6,["c",0,0,[0]]]]"#,
        r#""a.swift:Shop.open","events":[["r",7,["c",0,0,[["n","till"]]]]]"#,
        r#""a.swift:Shop.size","events":[["x",8,["c",0,0,[["n","oldValue"]]]]]"#,
        r#""a.swift:Shop.init","events":[["x",9,["n","size"]],["b"],["e"],["f"],["r",9,0],["j"]]"#,
        r#"["a",10,["buyer"],["c",0,0,[]],1],["r",10,["c",1,["n","self.till"],[["n","item"]]]]"#,
        r#"["self.till.add",10,"a.swift:Till.add",null,0]"#,
        r#""a.swift:Shop.subscript","events":[["r",11,["n","items"]]]"#,
        r#""a.swift:Shop.==","events":[["r",12,["c",0,0,[["n","a"],["n","b"]]]]]"#,
    ];
    both("type", body, &facts, &[r#"["MainActor""#, r#"["Hashable""#, r#"["n","throws"]"#]);
}

#[test]
fn a_case_written_without_its_type_is_a_reference() {
    let body = "enum State { case idle, active(Int); indirect case nested(State) }
struct Box { static let shared = Box(); func open(_ s: State) {} }
func run(box: Box?) {
    var state: State = .idle
    state = .active(3)
    box?.open(.idle)
    Box.shared.open(State.idle)
    if case .active(let n) = state, n > 1 { use(n) }
}
";
    let facts = [
        r#"["idle",4,"a.swift:State.idle",null,0]"#,
        r#"["active",5,"a.swift:State.active",null,0]"#,
        r#"["box.open",6,"a.swift:Box.open",null,0],["idle",6,"a.swift:State.idle",null,0]"#,
        r#"["Box.shared.open",7,"a.swift:Box.open",null,0],["State.idle",7,"a.swift:State.idle",null,0]"#,
        r#"["active",8,"a.swift:State.active",null,0]"#,
        r#"["a",8,["n"],["n","state"],0],["x",8,["n","n"]],["b"],["x",8,["c",8,0,[["n","n"]]]],["j"]"#,
    ];
    both("case", body, &facts, &[r#""a.swift:State.nested","events""#]);
}

#[test]
fn a_closure_runs_where_it_is_written_unless_it_is_named() {
    let body = r#"func total(items: [Item]) -> Int {
    items.filter { $0.ok }.forEach { item in
        add(item.cost)
    }
    Text("x").padding { 4 }
    let work = { @MainActor (a: Int, b) -> Int in join(a, b) }
    run { start() } done: { stop(work) }
    return items.reduce(0) { sum, item in sum + price(item) }
}
"#;
    let facts = [
        r#"["a",2,["$0"],["n","items"],0],["a",2,["item"],["n","items"],0]"#,
        r#"["add",3,null,null,0]"#,
        r#"[".padding",5,null,null,0]"#,
        r#""a.swift:work","events":[["r",6,["c",0,0,[["n","a"],["n","b"]]]]]"#,
        r#"["x",7,["c",5,0,[["c",6,0,[]],["k","done",["c",7,0,[["n","work"]]]]]]]"#,
        r#"["a",8,["sum","item"],["n","items"],0]"#,
    ];
    both("closure", body, &facts, &[r#"["padding""#, r#"["MainActor""#]);
}

#[test]
fn a_string_a_regex_and_a_condition_are_not_code() {
    let body = r##"func read(name: String, x: Int?) async throws {
    print("read \(load(name)) of \(name.count)", #"raw \(no()) \#(yes(x))"#)
    let m = name =~ /a\/b(c)/
    let ok = a < b && c > (d), made = Array<Int>(repeating: 0, count: 2)
    let t = x ?? zero(), u = ok ? one() : two()
    #if os(Linux)
    linux()
    #else
    other()
    #endif
    /* a /* nested() */ comment() */
    if #available(iOS 15, *) { fresh() }
}
"##;
    let facts = [
        r#"["x",2,["c",0,0,[["m",[["c",1,0,[["n","name"]]],["n","name.count"]]],["c",2,0,[["n","x"]]]]]]"#,
        r#"["a",3,["m"],["n","name"],0]"#,
        r#"["a",4,["ok"],["m",[["n","a"],["n","b"],["n","c"],["n","d"]]],0]"#,
        r#"["a",4,["made"],["c",3,0,[["k","repeating",0],["k","count",0]]],0]"#,
        r#"["a",5,["u"],["m",[["n","ok"],["c",5,0,[]],["c",6,0,[]]]],0]"#,
        r#"["x",7,["c",7,0,[]]],["x",9,["c",8,0,[]]],["b"],["x",12,["c",9,0,[]]],["j"]"#,
    ];
    both("text", body, &facts, &[r#"["no""#, r#"["os""#, r#"["nested""#, r#"["comment""#, r#"["available""#]);
}

#[test]
fn a_statement_is_read_by_its_shape() {
    let body = "func pick(_ x: State) throws {
    switch x {
    case .a where ready(x): one()
    case let .b(n), .c(let n): two(n)
    default: break
    }
    guard let y = find(x), let z else { throw Bad.missing }
    do { try open(y) } catch let e as IOError { log(e) } catch { fail(error) }
    for case let i? in list() where i > 0 { step(i) }
    repeat { again() } while more()
    defer { close(z) }
    let v = if y { left() } else { right() }
}
";
    let facts = [
        r#"["x",3,["c",1,0,[["n","x"]]]],["b"],["x",3,["c",2,0,[]]],["e"]"#,
        r#"["x",4,["c",5,0,[["n","n"]]]],["e"],["f"],["j"]"#,
        r#"["a",7,["y"],["c",6,0,[["n","x"]]],0],["b"],["e"],["f"],["x",7,["c",7,["n","Bad"],[]]],["j"]"#,
        r#"["e"],["a",8,["e"],0,0],["x",8,["c",9,0,[["n","e"]]]],["e"],["a",8,["error"],0,0]"#,
        r#"["a",9,["i"],["c",11,0,[]],0],["x",9,["n","i"]],["b"],["x",9,["c",12,0,[["n","i"]]]],["j"]"#,
        r#"["a",12,["v"],["m",[["c",16,0,[]],["c",17,0,[]]]],0]"#,
    ];
    both("statements", body, &facts, &["IOError"]);
}

#[test]
fn damaged_code_is_read_to_its_end() {
    for (name, body) in [("dots", "func f() { `..` }\n"), ("half", ".func..\n"), ("open", "(func..{ \"\\(a\n")] {
        for reader in [None, Some("--lexer"), Some("--deep")] {
            assert!(build(name, body, reader).contains(r#""files":1"#));
        }
    }
}

#[test]
fn static_singleton_and_self_factory_calls_resolve() {
    let body = r#"struct Helper {
    func run() {}
}
struct Runner {
    static let current = Self()
    static let fallback: Helper = make()
    func go() {}
}
func invoke() {
    Runner.current.go()
    Runner.fallback.run()
}
"#;
    let facts = [
        r#"["Runner.current.go",10,"a.swift:Runner.go",null,0]"#,
        r#"["Runner.fallback.run",11,"a.swift:Helper.run",null,0]"#,
    ];
    both("static_singleton", body, &facts, &[]);
}

fn build_multi(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-swift-multi-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    let _ = std::fs::remove_dir_all(&dir);
    for (rel, body) in files {
        let p = dir.join(rel);
        if let Some(parent) = p.parent() {
            std::fs::create_dir_all(parent).expect("parent directory");
        }
        std::fs::write(p, body).expect("sample file written");
    }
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

#[test]
fn visibility_inherits_in_public_enum_protocol_and_extension() {
    let body = r#"public enum Color {
    case red, green
    func hex() -> Int { 0 }
}
public protocol Runner {
    func go()
    var ready: Bool { get }
}
public struct Box {
    func stay() {}
}
public extension Box {
    func open() {}
    var label: String { "" }
    private(set) var tag: Int { get { 0 } set {} }
    private func secret() {}
    fileprivate func local() {}
    internal func inner() {}
    package func pkg() {}
}
"#;
    let facts = [
        r#""id":"a.swift:Color.red","name":"red","owner":"Color","file":"a.swift","line":2,"end_line":2,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Color.green","name":"green","owner":"Color","file":"a.swift","line":2,"end_line":2,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Runner.go","name":"go","owner":"Runner","file":"a.swift","line":6,"end_line":6,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.open","name":"open","owner":"Box","file":"a.swift","line":13,"end_line":13,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.label","name":"label","owner":"Box","file":"a.swift","line":14,"end_line":14,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.tag","name":"tag","owner":"Box","file":"a.swift","line":15,"end_line":15,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
    ];
    let absent = [
        r#""id":"a.swift:Color.hex","name":"hex","owner":"Color","file":"a.swift","line":3,"end_line":3,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.stay","name":"stay","owner":"Box","file":"a.swift","line":10,"end_line":10,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.secret","name":"secret","owner":"Box","file":"a.swift","line":16,"end_line":16,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.local","name":"local","owner":"Box","file":"a.swift","line":17,"end_line":17,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.inner","name":"inner","owner":"Box","file":"a.swift","line":18,"end_line":18,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
        r#""id":"a.swift:Box.pkg","name":"pkg","owner":"Box","file":"a.swift","line":19,"end_line":19,"kind":"function","lang":"SWIFT","params":[],"visibility":"public""#,
    ];
    both("visibility_inherit", body, &facts, &absent);
}

#[test]
fn cross_file_types_extensions_constructors_and_ambiguity() {
    let files = [
        (
            "core/Proto.swift",
            "public protocol Proto {\n    func protoStep()\n}\n",
        ),
        (
            "core/Box.swift",
            "public struct Box: Proto {\n    public init(_ v: Int) {}\n    public func ping() {}\n}\n",
        ),
        (
            "core/BoxExt.swift",
            "public extension Box {\n    func extra() {\n        self.ping()\n    }\n    static func make() -> Box { Box(1) }\n}\n",
        ),
        (
            "core/Use.swift",
            "func use(b: Box) {\n    let x = Box(2)\n    b.ping()\n    b.extra()\n    b.protoStep()\n    x.ping()\n    let y = Box.make()\n    y.extra()\n}\nfunc amb(d: Dup) {\n    d.clash()\n}\n",
        ),
        ("a/Dup.swift", "struct Dup { func clash() {} }\n"),
        ("b/Dup.swift", "struct Dup { func clash() {} }\n"),
    ];
    let audited = build_multi("xfile", &files, None);
    assert!(audited.contains(r#""fallbacks":0"#), "xfile falls back:\n{audited}");
    let facts = [
        r#"["self.ping",3,"core/Box.swift:Box.ping",null,0]"#,
        r#"["Box",5,"core/Box.swift:Box.init",null,1]"#,
        r#"["Box",2,"core/Box.swift:Box.init",null,1]"#,
        r#"["b.ping",3,"core/Box.swift:Box.ping",null,0]"#,
        r#"["b.extra",4,"core/BoxExt.swift:Box.extra",null,0]"#,
        r#"["b.protoStep",5,"core/Proto.swift:Proto.protoStep",null,0]"#,
        r#"["Box.make",7,"core/BoxExt.swift:Box.make",null,0]"#,
        r#"["d.clash",11,null,null,0]"#,
    ];
    for reader in ["--lexer", "--deep"] {
        let graph = build_multi("xfile", &files, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} missing {fact} in:\n{graph}");
        }
    }
}

#[test]
fn many_duplicate_keys_on_one_line_stay_consistent() {
    let mut body = String::with_capacity(600 * 12);
    for _ in 0..600 {
        body.push_str("func f() {} ");
    }
    body.push('\n');
    let facts = [
        r#""id":"a.swift:f""#,
        r#""id":"a.swift:f@1""#,
        r#""id":"a.swift:f@1#2""#,
        r#""id":"a.swift:f@1#599""#,
    ];
    both("dup_keys", &body, &facts, &[]);
}

#[test]
fn parenthesized_existential_and_generic_closure_types_resolve() {
    let body = r#"protocol Monitor {
    func track()
}
protocol Provider {
    func load()
}
struct Box<Value> {
    func write(_ f: () -> Void) {}
}
struct Client {
    var monitor: (any Monitor)?
    var provider: (any Provider & Sendable)?
    var cleanup: Box<(() -> Void)?>
    var pair: (Monitor, Provider)?
    var callback: (@Sendable (Monitor) -> Void)?
    func run(extra: inout (any Monitor)?) {
        monitor?.track()
        provider?.load()
        cleanup.write {}
        extra?.track()
        pair?.0.track()
        callback?(monitor!)
    }
}
"#;
    let facts = [
        r#"["monitor.track",17,"a.swift:Monitor.track",null,0]"#,
        r#"["provider.load",18,"a.swift:Provider.load",null,0]"#,
        r#"["cleanup.write",19,"a.swift:Box.write",null,0]"#,
        r#"["extra.track",20,"a.swift:Monitor.track",null,0]"#,
    ];
    let absent = [
        r#"["pair.track",21,"a.swift:Monitor.track""#,
        r#"["callback",22,"a.swift:Monitor"#,
    ];
    both("paren_existential", body, &facts, &absent);
}

#[test]
fn self_params_and_optional_unwrap_bindings_resolve() {
    let body = r#"protocol Monitor {
    func ping()
}
struct Session {
    static let shared = Self()
    var monitor: (any Monitor)?
    func step() {}
    func merge(_ other: Self) {
        other.step()
        let copy = Self()
        copy.step()
        guard let active = monitor else { return }
        active.ping()
        if let mirrored = self.monitor {
            mirrored.ping()
        }
        let ref = Session.shared
        ref.step()
    }
}
"#;
    let facts = [
        r#"["other.step",9,"a.swift:Session.step",null,0]"#,
        r#"["copy.step",11,"a.swift:Session.step",null,0]"#,
        r#"["active.ping",13,"a.swift:Monitor.ping",null,0]"#,
        r#"["mirrored.ping",15,"a.swift:Monitor.ping",null,0]"#,
        r#"["ref.step",18,"a.swift:Session.step",null,0]"#,
    ];
    both("self_and_unwrap", body, &facts, &[]);
}

#[test]
fn cross_file_property_chains_super_and_nested_closures_resolve() {
    let files = [
        (
            "Monitor.swift",
            r#"public protocol EventMonitor {
    func track()
}
public class Box {
    public static let shared = Box()
    public func open() {}
}
"#,
        ),
        (
            "BaseRequest.swift",
            r#"public class BaseRequest {
    public let eventMonitor: (any EventMonitor)?
    public let box: Box
    public init(box: Box) { self.box = box; self.eventMonitor = nil }
    public func reset() {}
    public func cancel() {}
}
"#,
        ),
        (
            "SubRequest.swift",
            r#"public class SubRequest: BaseRequest {
    public init(item: Box) {
        super.init(box: item)
    }
    public override func reset() {
        super.reset()
        self.eventMonitor?.track()
        eventMonitor?.track()
        Box.shared.open()
        self.box.open()
        let parser = { [weak self] in
            self?.cancel()
        }
        parser()
    }
}
func drive(req: SubRequest) {
    req.box.open()
}
"#,
        ),
    ];
    let want = [
        r#"["super.init",3,"BaseRequest.swift:BaseRequest.init",null,1]"#,
        r#"["super.reset",6,"BaseRequest.swift:BaseRequest.reset",null,0]"#,
        r#"["self.eventMonitor.track",7,"Monitor.swift:EventMonitor.track",null,0]"#,
        r#"["eventMonitor.track",8,"Monitor.swift:EventMonitor.track",null,0]"#,
        r#"["Box.shared.open",9,"Monitor.swift:Box.open",null,0]"#,
        r#"["self.box.open",10,"Monitor.swift:Box.open",null,0]"#,
        r#"["self.cancel",12,"BaseRequest.swift:BaseRequest.cancel",null,0]"#,
        r#"["req.box.open",18,"Monitor.swift:Box.open",null,0]"#,
    ];
    for reader in [None, Some("--lexer"), Some("--deep")] {
        let out = build_multi("cross_chains_super", &files, reader);
        assert!(out.contains(r#""fallbacks":0"#), "reader={reader:?}\n{out}");
        for needle in want {
            assert!(out.contains(needle), "missing {needle} for reader={reader:?}\n{out}");
        }
    }
}

#[test]
fn declared_return_types_resolve_chained_and_assigned_calls() {
    let files = [
        (
            "Builder.swift",
            r#"public class Worker {
    public func run() {}
}
public class Builder {
    public func validate() -> Self { return self }
    public func build() -> Worker { return makeWorker() }
}
public func makeBuilder() -> Builder {
    return createExternally()
}
"#,
        ),
        (
            "Use.swift",
            r#"func localWorker() -> Worker {
    return makeExternal()
}
func execute() {
    makeBuilder().validate().build().run()
    let w = localWorker()
    w.run()
}
"#,
        ),
    ];
    let want = [
        r#"[".validate",5,"Builder.swift:Builder.validate",null,0]"#,
        r#"[".build",5,"Builder.swift:Builder.build",null,0]"#,
        r#"[".run",5,"Builder.swift:Worker.run",null,0]"#,
        r#"["w.run",7,"Builder.swift:Worker.run",null,0]"#,
    ];
    for reader in [None, Some("--lexer"), Some("--deep")] {
        let out = build_multi("return_chains", &files, reader);
        assert!(out.contains(r#""fallbacks":0"#), "reader={reader:?}\n{out}");
        for needle in want {
            assert!(out.contains(needle), "missing {needle} for reader={reader:?}\n{out}");
        }
    }
}
