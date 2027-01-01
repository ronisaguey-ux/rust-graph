//! D facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows one reader writes for `files`.
fn build(files: &[(&str, &str)], reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-d-{}-{}{reader}", std::process::id(), files[0].0.replace('/', "-")));
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a file stands in a directory")).expect("a temporary directory");
        std::fs::write(path, body).expect("the sample is written");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(out.status.success(), "{reader} ends with {}", out.status);
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    let rows = ["\"id\":", "\"module\":", "\"caller\":", "\"events\":"];
    let kept: Vec<&str> = graph.lines().filter(|line| rows.iter().any(|row| line.contains(row))).collect();
    kept.join("\n")
}

fn readers() -> &'static [&'static str] {
    if cfg!(all(feature = "deep", feature = "parser")) { &["--lexer", "--deep"] } else { &["--lexer"] }
}

/// The record of `files`, which is the same from every reader.
#[track_caller]
fn record(files: &[(&str, &str)]) -> String {
    let mut records: Vec<String> = readers().iter().map(|reader| build(files, reader)).collect();
    assert!(records.windows(2).all(|pair| pair[0] == pair[1]), "the readers differ:\n{}", records.join("\n\n"));
    records.swap_remove(0)
}

#[track_caller]
fn holds(record: &str, facts: &[&str]) {
    for fact in facts {
        assert!(record.contains(fact), "no {fact} in:\n{record}");
    }
}

#[test]
fn a_type_owns_its_functions_and_names_its_bases() {
    let body = r##"module shapes;
class Shape : Base!int, Drawable
{
    private string name;
    int[] sizes = [1, two(2)];
    this(string name, int scale = unit(2)) { this.name = name; super(name); }
    ~this() { release(); }
    invariant { check(sizes); }
    @property int area() const pure => sizes[0] * scale(this);
    T grow(T)(T by) if (isNumeric!T)
    in (by > low()) out (r; r > 0)
    {
        return cast(T) (by + this.area);
    }
    abstract void later();
}
enum Kind { circle, square = side(4) }
enum limit = compute!10(3);
unittest { auto s = new Shape("a"); s.area.writeln; }
version (Windows) { int a; } else debug { trace(); } else { void posix() {} }
mixin Counter!(int);
"##;
    holds(&record(&[("shapes.d", body)]), &[
        r#""name":"Shape","owner":"","file":"shapes.d","line":2,"end_line":16,"kind":"class""#,
        r#""name":"~this","owner":"Shape""#,
        r#""name":"grow","owner":"Shape","file":"shapes.d","line":10,"end_line":14"#,
        r#""name":"later","owner":"Shape""#,
        r#""name":"posix""#,
        r#"["a",5,["sizes"],["c",0,0,[0]],0]"#,
        r#"["a",6,["scale"],["c",0,0,[0]],1],["a",6,["self.name"],["n","name"],0],["x",6,["c",1,0,[["n","name"]]]]"#,
        r#"["r",9,["m",[["n","sizes"],["c",0,0,[["n","self"]]]]]]"#,
        r#"["x",11,["m",[["n","by"],["c",0,0,[]]]]]"#,
        r#"["r",13,["m",[["n","by"],["n","self.area"]]]]"#,
        r#"["a",18,["limit"],["c",2,0,[0]],0]"#,
        r#"["x",19,["c",1,["n","s.area"],[]]]"#,
        r#"["x",21,["c",4,0,[]]]"#,
    ]);
}

#[test]
fn a_body_branches_loops_and_ends_with_its_value() {
    let body = r##"int run(int[] xs, File out1)
{
    const head = xs.length > 0 ? first(xs) : second(xs);
    int a = 1, b = two(a), c;
    foreach (i, ref x; pairs(xs)) { if (x == 2 && !skip(x)) continue; else if (x) total += x; }
    for (int k = start(); k < stop(k); k++) turn(k);
    switch (head) { case 1: case 2: low(); break; case 3: .. case 5: mid(); break; default: high(); }
    try { risky(head); } catch (IOException e) { log(e.msg); } finally { out1.close(); }
    if (auto m = find(xs)) use(m); else throw new Error("no " ~ text(b));
    p.x = q[idx(1)]; q[1] = 4; p.at(1).z = 5; b += 1; b++;
    return head;
}
"##;
    holds(&record(&[("flow.d", body)]), &[
        r#"["a",3,["head"],["m",[["n","xs.length"],["c",0,0,[["n","xs"]]],["c",1,0,[["n","xs"]]]]],0]"#,
        r#"["a",4,["a"],0,0],["a",4,["b"],["c",2,0,[["n","a"]]],0],["a",5,["i","x"],["c",3,0,[["n","xs"]]],0]"#,
        r#"["a",5,["total"],["n","x"],1]"#,
        r#"["b"],["x",6,["c",7,0,[["n","k"]]]],["x",6,["n","k"]],["j"]"#,
        r#"["x",7,["n","head"]],["b"],["x",7,["c",8,0,[]]],["e"],["x",7,["c",9,0,[]]],["e"],["f"],["x",7,["c",10,0,[]]],["j"]"#,
        r#"["e"],["a",8,["e"],0,0],["x",8,["c",12,0,[["n","e.msg"]]]]"#,
        r#"["e"],["f"],["x",9,["c",16,0,[["c",17,0,[["n","b"]]]]]]"#,
        r#"["a",10,["p.x"],["m",[["n","q"],["c",18,0,[0]]]],0],["a",10,["q"],0,1]"#,
        r#"["a",10,["b"],0,1],["x",10,["n","b"]]"#,
        r#"["r",11,["n","head"]]"#,
    ]);
}

#[test]
fn a_template_argument_is_not_what_is_called() {
    let body = r##"void run(int[] xs)
{
    auto a = to!string(xs);
    auto b = xs.map!(v => v * by(v)).filter!((v) { save(v); return v; }).array;
    each(xs, delegate int(int v) { return nested(v); });
    Point p = {x: 1, y: get(2)};
    auto o = new Shape("a"), q = new int[size(3)];
    fmt(value: 3, "x");
    Region!(n => max(n, 1)) region;
    done;
}
"##;
    let calls = record(&[("calls.d", body)]);
    holds(&calls, &[
        r#"["a",3,["a"],["c",0,0,[["n","xs"]]],0]"#,
        r#"["x",5,["c""#,
        r#"["k","value",0]"#,
        r#""symbol":"calls.d:<anonymous>@4""#,
    ]);
    for name in ["to", "xs.map", ".filter", "by", "nested", "get", "Shape", "size", "max", "done"] {
        assert!(calls.contains(&format!("[\"{name}\",")), "no call to {name} in:\n{calls}");
    }
    assert!(!calls.contains(r#"["string","#), "the type is no callee:\n{calls}");
}

#[test]
fn an_import_binds_what_a_module_declares_or_hands_on() {
    let shapes = "module geo.shapes;\nclass Shape { this(int n) {} static Shape make() { return new Shape(1); } }\nint twice(int v) { return v * 2; }\n";
    let used = r##"import all;
import geo.shapes : keep = twice;
void go()
{
    auto s = new Shape(3);
    keep(4);
    Shape.make();
    twice(1);
}
"##;
    let files = [
        ("used.d", used),
        ("all.d", "module all;\npublic import geo;\n"),
        ("geo/package.d", "module geo;\npublic import geo.shapes;\n"),
        ("geo/shapes.d", shapes),
        ("hidden.d", "module hidden;\nimport geo.shapes;\n"),
        ("blind.d", "import hidden;\nvoid look() { twice(1); }\n"),
    ];
    let bound = record(&files);
    holds(&bound, &[
        r#""caller":"used.d:go","callee":"geo/shapes.d:Shape","line":5"#,
        r#""caller":"used.d:go","callee":"geo/shapes.d:twice","line":6"#,
        r#""caller":"used.d:go","callee":"geo/shapes.d:Shape.make","line":7"#,
        r#""caller":"used.d:go","callee":"geo/shapes.d:twice","line":8"#,
        r#""module":"geo.shapes","name":"twice","alias":"keep","star":false"#,
    ]);
    assert!(!bound.contains(r#""caller":"blind.d:look""#), "`hidden` keeps its import to itself:\n{bound}");
}

#[test]
fn a_declared_type_leads_to_its_method() {
    let body = r##"struct Box { int volume(int k) { return k; } }
struct Can { int volume(int k) { return k; } }
void one(Box b) { b.volume(2); }
void two(Box c) { c.volume(2); }
void three(Can c) { c.volume(2); }
void four() { auto b = find(); }
"##;
    let bound = record(&[("typed.d", body)]);
    holds(&bound, &[r#""caller":"typed.d:one","callee":"typed.d:Box.volume""#]);
    for name in ["two", "three"] {
        assert!(!bound.contains(&format!("\"caller\":\"typed.d:{name}\",")), "`c` has two types:\n{bound}");
    }
}

#[test]
fn a_static_import_requires_qualification() {
    let helper = "module util.math;\nint cube(int n) { return n * n * n; }\n";
    let main = r##"static import util.math;
void run() {
    util.math.cube(2);
    cube(3);
}
"##;
    let bound = record(&[("main.d", main), ("util/math.d", helper)]);
    holds(&bound, &[
        r#""module":"util.math","name":"","alias":"util.math","star":false"#,
        r#""caller":"main.d:run","callee":"util/math.d:cube","line":3"#,
    ]);
    assert!(!bound.contains(r#""module":"util.math","name":"","alias":"util.math","star":true"#), "static import must not emit a star import:\n{bound}");
    assert!(!bound.contains(r#""caller":"main.d:run","callee":"util/math.d:cube","line":4"#), "unqualified call must not bind through static import:\n{bound}");
}

#[test]
fn an_open_import_reaches_a_typed_variable_and_its_methods() {
    let bx = "module box;\nstruct Box { int volume(int k) { return k; } }\n";
    let main = r##"import box;
void param(Box b) { b.volume(2); }
void local() { Box c; c.volume(3); }
void made() { auto d = new Box(); d.volume(4); }
"##;
    let bound = record(&[("box.d", bx), ("main.d", main)]);
    holds(&bound, &[
        r#""caller":"main.d:param","callee":"box.d:Box.volume""#,
        r#""caller":"main.d:local","callee":"box.d:Box.volume""#,
        r#""caller":"main.d:made","callee":"box.d:Box.volume""#,
    ]);
}

#[test]
fn default_typed_params_and_qualified_constructors_bind_methods() {
    let body = r##"struct Box { int volume(int k) { return k; } }
void defaulted(Box b = Box.init) { b.volume(2); }
void qualified() { auto q = new pkg.Box(1); q.volume(3); }
"##;
    let bound = record(&[("defaults.d", body)]);
    holds(&bound, &[
        r#""caller":"defaults.d:defaulted","callee":"defaults.d:Box.volume""#,
        r#""caller":"defaults.d:qualified","callee":"defaults.d:Box.volume""#,
    ]);
}

#[test]
fn cross_file_inheritance_and_constructors_bind_inherited_methods() {
    let base = r##"module base_mod;
class Grand {
    void root() {}
}
class Base : Grand {
    this(int x) {}
    void baseMethod() {}
}
"##;
    let reexport = "module reexport;\npublic import base_mod;\n";
    let sub = r##"module sub_mod;
import reexport;
class Child : Base {
    this() { super(1); }
    void own() {
        baseMethod();
        root();
        this.baseMethod();
    }
}
"##;
    let caller = r##"module caller_mod;
import sub_mod;
void useChild(Child c) {
    c.baseMethod();
    c.root();
}
"##;
    let bound = record(&[
        ("caller_mod.d", caller),
        ("sub_mod.d", sub),
        ("reexport.d", reexport),
        ("base_mod.d", base),
    ]);
    holds(&bound, &[
        r#""caller":"sub_mod.d:Child.this","callee":"base_mod.d:Base.this""#,
        r#""caller":"sub_mod.d:Child.own","callee":"base_mod.d:Base.baseMethod","line":6"#,
        r#""caller":"sub_mod.d:Child.own","callee":"base_mod.d:Grand.root","line":7"#,
        r#""caller":"sub_mod.d:Child.own","callee":"base_mod.d:Base.baseMethod","line":8"#,
        r#""caller":"caller_mod.d:useChild","callee":"base_mod.d:Base.baseMethod","line":4"#,
        r#""caller":"caller_mod.d:useChild","callee":"base_mod.d:Grand.root","line":5"#,
    ]);
}

#[test]
fn super_method_calls_resolve_across_files() {
    let parent = "module parent_mod;\nclass Parent { void render() {} }\n";
    let derived = r##"module derived_mod;
import parent_mod;
class Derived : Parent {
    override void render() { super.render(); }
}
"##;
    let bound = record(&[("derived_mod.d", derived), ("parent_mod.d", parent)]);
    holds(&bound, &[
        r#""caller":"derived_mod.d:Derived.render","callee":"parent_mod.d:Parent.render","line":4,"kind":"call","tag":"EXTRACTED","strategy":"super""#,
        r#""caller":"derived_mod.d:Derived.render","callee":"parent_mod.d:Parent.render","line":4,"kind":"inherit","tag":"EXTRACTED","strategy":"override""#,
    ]);
}

#[test]
fn declared_return_types_and_uppercase_functions_bind_methods() {
    let body = r##"struct Box {
    int open() { return 1; }
    Box next() { return this; }
}
Box makeBox() { return Box(); }
Box UPPERCASEFactory() { return Box(); }
void useRet() {
    auto a = makeBox();
    a.open();
    auto b = UPPERCASEFactory();
    b.open();
    auto c = a.next();
    c.open();
}
"##;
    let bound = record(&[("ret_mod.d", body)]);
    holds(&bound, &[
        r#""caller":"ret_mod.d:useRet","callee":"ret_mod.d:Box.open","line":9"#,
        r#""caller":"ret_mod.d:useRet","callee":"ret_mod.d:Box.open","line":11"#,
        r#""caller":"ret_mod.d:useRet","callee":"ret_mod.d:Box.next","line":12"#,
        r#""caller":"ret_mod.d:useRet","callee":"ret_mod.d:Box.open","line":13"#,
    ]);
}
