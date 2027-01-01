//! Julia facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows of `body`, one build per reader.
fn record(file: &str, body: &str) -> String {
    let mut records = Vec::new();
    for reader in ["--lexer", "--deep"] {
        if reader == "--deep" && !cfg!(all(feature = "deep", feature = "parser")) {
            continue;
        }
        let dir = std::env::temp_dir().join(format!("rg-julia-{}-{file}{reader}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary directory");
        std::fs::write(dir.join(file), body).expect("the sample is written");
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
            .output()
            .expect("the binary runs");
        std::fs::remove_dir_all(&dir).expect("the directory is removed");
        let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
        let rows = ["\"id\":", "\"module\":", "\"caller\":", "\"events\":"];
        let kept: Vec<&str> = graph.lines().filter(|line| rows.iter().any(|row| line.contains(row))).collect();
        records.push(kept.join("\n"));
    }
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
fn a_newline_ends_a_statement_only_outside_parentheses() {
    let body = r##"x = f(a,
  b)
y = a +
  b
g(1)
  -c
[p -q; r]
@info "s" p(x) -q
@show(x) + 1
"##;
    holds(&record("newline.jl", body), &[
        r#"["a",1,["x"],["c",0,0,[["n","a"],["n","b"]]],0],["a",3,["y"],["m",[["n","a"],["n","b"]]],0]"#,
        r#"["x",5,["c",1,0,[0]]],["x",6,["n","c"]],["x",7,["m",[["n","p"],["n","q"],["n","r"]]]]"#,
        r#"["x",8,["c",2,0,[0,["c",3,0,[["n","x"]]],["n","q"]]]],["x",9,["c",4,0,[["n","x"]]]]"#,
    ]);
}

#[test]
fn a_definition_is_named_by_its_signature() {
    let body = r##"module Shapes
area(w, h::Real = side(w); scale=1) = w * h * scale
function Base.show(io::IO, x::Vector{T}) where {T<:Real}
  print(io, x)
end
sq = k -> k^2
Base.:(==)(a::A, b::A) = same(a, b)
(f::Filter)(x) = f.go(x)
macro twice(e)
  esc(e)
end
map(xs) do x, y
  p(x)
end
sort(xs, by = i -> q(i))
filter(function (i) r(i) end, xs)
end
macro stop end
f(@nospecialize(t = d(x))) = t
"##;
    holds(&record("names.jl", body), &[
        r#""name":"Shapes","owner":"","file":"names.jl","line":1,"end_line":17,"kind":"class""#,
        r#""name":"area","owner":"Shapes","file":"names.jl","line":2,"end_line":2,"kind":"function","lang":"JL","params":["w","h","scale"]"#,
        r#""name":"show","owner":"Base","file":"names.jl","line":3,"end_line":5"#,
        r#""name":"sq","owner":"Shapes","file":"names.jl","line":6"#,
        r#""name":"==","owner":"Base","file":"names.jl","line":7"#,
        r#""name":"(::Filter)","owner":"Shapes","file":"names.jl","line":8"#,
        r#""name":"@twice","owner":"Shapes","file":"names.jl","line":9,"end_line":11"#,
        r#"["x",12,["c",0,0,[["n","xs"]]]],["b"],["x",13,["c",1,0,[["n","x"]]]],["j"]"#,
        r#"["x",15,["c",2,0,[["n","xs"],["k","by",["c",3,0,[["n","i"]]]]]]],["x",16,["c",4,0,[0,["n","xs"]]]]"#,
        r#"["a",2,["h"],["c",0,0,[["n","w"]]],1]"#,
        r#""name":"@stop","owner":"","file":"names.jl","line":18"#,
        r#"["a",19,["t"],["c",0,0,[["n","x"]]],1]"#,
    ]);
}

#[test]
fn a_bare_call_reaches_a_function_with_many_methods() {
    let body = r##"module Shapes
area(x::Square) = x.side^2
area(x::Circle) = x.radius^2
Base.show(io, x) = print(io, area(x))
twice(x) = 2area(x)
end
area(1)
"##;
    let record = record("methods.jl", body);
    holds(&record, &[
        r#""caller":"methods.jl:Base.show","callee":"methods.jl:Shapes.area","line":4"#,
        r#""caller":"methods.jl:Shapes.twice","callee":"methods.jl:Shapes.area","line":5"#,
        r#""caller":"methods.jl:<module>","callee":"methods.jl:Shapes.area","line":7"#,
    ]);
}

#[test]
fn a_type_holds_its_constructors() {
    let body = r##"abstract type Shape <: Any end
"""docs"""
Base.@kwdef mutable struct Circle{T<:Real} <: Shape
  r::T = one(T)
  const name::String
  Circle(r) = new{typeof(r)}(r)
end
primitive type Byte 8 end
"##;
    holds(&record("types.jl", body), &[
        r#""kind":"class","lang":"JL","params":[],"bases":["Any"]"#,
        r#""name":"Circle","owner":"","file":"types.jl","line":3,"end_line":7,"kind":"class","lang":"JL","params":[],"bases":["Shape"]"#,
        r#""name":"Circle","owner":"Circle","file":"types.jl","line":6"#,
        r#""name":"Byte","owner":"","file":"types.jl","line":8"#,
        r#"["x",3,["c",0,0,[0]]],["a",4,["r"],["c",1,0,[["n","T"]]],0]"#,
    ]);
}

#[test]
fn an_assignment_stores_into_the_name_under_it() {
    let body = r##"x[f(i)] = 2
a.b.c = v
a.b += w
n, (m, k) = pair()
x .= g.(y)
r::Int = 3
const Z = z()
a = b = 3
let p = x,
    q = r
  p + q
end
"##;
    holds(&record("assign.jl", body), &[
        r#"["x",1,["c",0,0,[["n","i"]]]],["a",1,["x"],0,1],["a",2,["a.b.c"],["n","v"],0],["a",3,["a.b"],["n","w"],1]"#,
        r#"["a",4,["n","m","k"],["c",1,0,[]],0],["a",5,["x"],["c",2,0,[["n","y"]]],1],["a",6,["r"],0,0]"#,
        r#"["a",7,["Z"],["c",3,0,[]],0],["a",8,["b"],0,0],["a",8,["a"],["n","b"],0]"#,
        r#"["a",9,["p"],["n","x"],0],["a",10,["q"],["n","r"],0],["x",11,["m",[["n","p"],["n","q"]]]]"#,
    ]);
}

#[test]
fn control_flow_is_a_value() {
    let body = r##"z = if a
  t = p(1)
  t
elseif b
  q(2)
else
  0
end
for i in xs, j = 1:n
  k(i, j)
end
while ready()
  step()
end
try
  risky()
catch err
  log(err)
else
  fine()
finally
  done()
end
v = c ? d(1) : e(2)
ok && stop()
"##;
    holds(&record("control.jl", body), &[
        r#"["x",1,["n","a"]],["b"],["a",2,["t"],["c",0,0,[0]],0],["e"],["x",4,["n","b"]],["e"],["f"],["j"],["a",1,["z"],["m",[["n","t"],["c",1,0,[0]]]],0]"#,
        r#"["b"],["a",9,["i"],["n","xs"],0],["a",9,["j"],["n","n"],0],["x",10,["c",2,0,[["n","i"],["n","j"]]]],["j"]"#,
        r#"["x",12,["c",3,0,[]]],["b"],["x",13,["c",4,0,[]]],["j"]"#,
        r#"["b"],["x",16,["c",5,0,[]]],["e"],["a",17,["err"],0,0],["x",18,["c",6,0,[["n","err"]]]],["e"],["f"],["x",20,["c",7,0,[]]],["e"],["x",22,["c",8,0,[]]],["j"]"#,
        r#"["a",24,["v"],["m",[["n","c"],["c",9,0,[0]],["c",10,0,[0]]]],0]"#,
    ]);
}

#[test]
fn an_import_names_what_it_binds() {
    let body = r##"using LinearAlgebra, Base.Threads
using Printf: @printf, @sprintf as sp
import ..Inner: f, +
import Foo as F
export f
include("util.jl")
"##;
    holds(&record("imports.jl", body), &[
        r#""module":"Base.Threads","name":"","alias":"Threads""#,
        r#""module":"Printf.@printf","name":"","alias":"@printf""#,
        r#""module":"Printf.@sprintf","name":"","alias":"sp""#,
        r#""module":"..Inner.+","name":"","alias":"+""#,
        r#""module":"Foo","name":"","alias":"F""#,
        r#""module":"util.jl","name":"","alias":"util.jl","star":true"#,
    ]);
}

#[test]
fn import_paths_keep_their_parenthesized_and_dotted_names() {
    let body = r##"import A.B: C.d, e
import A.B: C.d as x
using X, Y: z
import Foo: (@m)
"##;
    let rec = record("import_paths.jl", body);
    holds(&rec, &[
        r#""module":"A.B.C.d","name":"","alias":"d""#,
        r#""module":"A.B.e","name":"","alias":"e""#,
        r#""module":"A.B.C.d","name":"","alias":"x""#,
        r#""module":"X","name":"","alias":"X""#,
        r#""module":"Y.z","name":"","alias":"z""#,
        r#""module":"Foo.@m","name":"","alias":"@m""#,
    ]);
    assert!(!rec.contains(r#""alias":"C.d""#), "a dotted import used the whole path as its alias:\n{rec}");
    assert!(!rec.contains(r#""module":"Y","name":""#), "a colon path was split into separate imports:\n{rec}");
}

#[test]
fn a_string_runs_only_what_it_interpolates() {
    let body = r##"s = "a $x b $(f(y)) \$z"
r"no $(g(1))"
c = 'x'
t = """
  $(h(2))
"""
:(quoted(1))
a'b'
#= comment(1) #= nested(2) =# =#
"##;
    holds(&record("strings.jl", body), &[
        r#"["a",1,["s"],["m",[["n","x"],["c",0,0,[["n","y"]]]]],0],["a",3,["c"],0,0],["a",4,["t"],["c",1,0,[0]],0]"#,
        r#""calls":[["f",1,null,null,0],["h",5,null,null,0],["quoted",7,null,null,0]]"#,
    ]);
}

#[test]
fn a_value_is_read_through_its_brackets() {
    let body = r##"f(x)[g(i)].h(1)
Vector{Float64}(undef, n)
xs |> sum |> print
w = [p(x) for x in q(xs) if r(x)]
f(xs...; key = val, other)
a[end].b
x::T
"##;
    holds(&record("values.jl", body), &[
        r#"["x",2,["c",3,0,[["n","undef"],["n","n"]]]],["x",3,["c",5,0,[["c",4,0,[["n","xs"]]]]]]"#,
        r#"["a",4,["w"],["m",[["c",6,0,[["n","x"]]],["n","x"],["c",7,0,[["n","xs"]]],["c",8,0,[["n","x"]]]]],0]"#,
        r#"["x",5,["c",9,0,[["n","xs"],["k","key",["n","val"]],["n","other"]]]],["x",6,["n","a"]],["x",7,["n","x"]]"#,
    ]);
}

#[test]
fn colon_operator_and_where_clause_callables_are_named() {
    let body = r##"import .Base: +, (:)
(:)(a::Real, b::Real) = range(a, b)
function (:)(start::T, step::T, stop::T) where T
  StepRange(start, step, stop)
end
(Array{T, N} where T)(x) = copy(x)
(PT::Type{Ptr{T}} where T)(x) = bitcast(PT, x)
"##;
    let rec = record("callables.jl", body);
    holds(&rec, &[
        r#""module":".Base.:","name":"","alias":":""#,
        r#""name":":","owner":"","file":"callables.jl","line":2,"end_line":2,"kind":"function""#,
        r#""name":":","owner":"","file":"callables.jl","line":3,"end_line":5,"kind":"function""#,
        r#""name":"Array","owner":"","file":"callables.jl","line":6,"end_line":6,"kind":"function""#,
        r#""name":"(::Type)","owner":"","file":"callables.jl","line":7,"end_line":7,"kind":"function""#,
    ]);
    assert!(!rec.contains("<anonymous>"), "unexpected anonymous symbol in:
{rec}");
}

#[test]
fn qualified_and_two_arg_include_record_imports() {
    let body = r##"Base.include("Base.jl")
include(Core, "optimized_generics.jl")
Base.include(BaseDocs, "intrinsicsdocs.jl")
"##;
    holds(&record("includes.jl", body), &[
        r#""module":"Base.jl","name":"","alias":"Base.jl","star":true"#,
        r#""module":"optimized_generics.jl","name":"","alias":"optimized_generics.jl","star":true"#,
        r#""module":"intrinsicsdocs.jl","name":"","alias":"intrinsicsdocs.jl","star":true"#,
    ]);
}

#[test]
fn callable_receivers_typeof_callables_and_computed_names_keep_params() {
    let body = r##"(f::Filter)(x) = f.go(x)
(::Filter)(x) = x
function (P::Type{Pair{A, B}})(a, b) where {A, B}
  Pair(a, b)
end
(f::typeof(Typeof))(x) = typeof(x)
(g::typeof(Base.show))(io, x) = Base.show(io, x)
function $(esc(name))(x::Int, y = d(x))
  x + y
end
"##;
    let rec = record("callable_params.jl", body);
    holds(&rec, &[
        r#""name":"(::Filter)","owner":"","file":"callable_params.jl","line":1,"end_line":1,"kind":"function","lang":"JL","params":["f","x"]"#,
        r#""name":"(::Filter)","owner":"","file":"callable_params.jl","line":2,"end_line":2,"kind":"function","lang":"JL","params":["x"]"#,
        r#""name":"(::Type)","owner":"","file":"callable_params.jl","line":3,"end_line":5,"kind":"function","lang":"JL","params":["P","a","b"]"#,
        r#""name":"(::typeof(Typeof))","owner":"","file":"callable_params.jl","line":6,"end_line":6,"kind":"function","lang":"JL","params":["f","x"]"#,
        r#""name":"(::typeof(Base.show))","owner":"","file":"callable_params.jl","line":7,"end_line":7,"kind":"function","lang":"JL","params":["g","io","x"]"#,
        r#""name":"<anonymous>@8","owner":"","file":"callable_params.jl","line":8,"end_line":10,"kind":"function","lang":"JL","params":["x","y"]"#,
        r#"["a",8,["y"],["c",0,0,[["n","x"]]],1]"#,
    ]);
    assert!(!rec.contains("<anonymous>@6"), "typeof callable fell back to anonymous:\n{rec}");
    assert!(!rec.contains("<anonymous>@7"), "qualified typeof callable fell back to anonymous:\n{rec}");
}
