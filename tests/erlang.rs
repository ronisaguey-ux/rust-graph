//! Erlang facts: what an expression writes, from the lexer and, in a build that has
//! it, from the CST. Both readers write one record.

use std::process::Command;

/// The symbols, imports, edges and flows one reader writes for `body`.
fn build(file: &str, body: &str, reader: &str) -> String {
    let dir = std::env::temp_dir().join(format!("rg-erlang-{}-{file}{reader}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    std::fs::write(dir.join(file), body).expect("the sample is written");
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

/// The record of `body`, which is the same from every reader.
#[track_caller]
fn record(file: &str, body: &str) -> String {
    let mut records: Vec<String> = readers().iter().map(|reader| build(file, body, reader)).collect();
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
fn a_module_offers_its_exports_and_finds_other_modules_by_name() {
    let body = r##"-module(shop).
-behaviour(gen_server).
-export([start/1, price/2]).
-import(lists, [map/2, sum/1]).
-include("shop.hrl").
-define(SERVER, ?MODULE).
-define(TAX(X), rate(X)).
-define(unused, (open(a)).
-record(item, {name :: atom(), price = base(1)}).
-spec start(pid()) -> {ok, pid()}.

start(Owner) ->
    gen_server:start_link({local, ?SERVER}, ?MODULE, [Owner], []).

price(#item{price = P} = Item, Rate) when is_number(Rate), P > 0 ->
    shop:total([P, ?TAX(Rate)]) + Item#item.price;
price(_, "a" ++ Rest) ->
    ?MODULE:total(Rest).

price(Item) -> price(Item, 1).

total(Items) ->
    {Sum, [Head | _]} = split(Items),
    other:log(Sum),
    Head.

'Split it'(L) -> sum(map(fun price/1, L)).
"##;
    let shop = record("shop.erl", body);
    holds(&shop, &[
        r#""name":"start","owner":"","file":"shop.erl","line":12,"end_line":13,"kind":"function""#,
        r#""params":["Item","Rate"],"visibility":"public""#,
        r#""name":"Split it""#,
        r#""line":2,"module":"gen_server""#,
        r#""module":"lists","name":"map""#,
        r#""module":"shop.hrl""#,
        r#""line":24,"module":"other""#,
        r#"["x",7,["c",0,0,[["n","X"]]]]"#,
        r#"["x",8,["c",1,0,[0]]]"#,
        r#"["x",9,["c",2,0,[0]]]"#,
        r#"["r",13,["c",0,0,[["n","SERVER"],0,["n","Owner"],0]]]"#,
        r#"["a",15,["P"],["n","Item"],0]"#,
        r#"["r",16,["m",[["c",1,0,[["m",[["n","P"],["c",2,0,[["n","Rate"]]]]]]],["n","Item.price"]]]]"#,
        r#"["a",17,["Rest"],["n","Rate"],0]"#,
        r#"["total",18,"shop.erl:total",null,0]"#,
        r#"["a",23,["Sum","Head"],["c",0,0,[["n","Items"]]],0]"#,
        r#"["r",27,["c",0,0,[["c",1,0,[["n","price"],["n","L"]]]]]]"#,
    ]);
    assert!(!shop.contains(r#"["start",10"#), "a type is no call:\n{shop}");
}

#[test]
fn clauses_are_arms_and_their_patterns_store() {
    let body = r##"wait(Ref) ->
    X = case get(Ref) of
        {ok, V} when V > 1; is_atom(V) -> use(V);
        error -> none
    end,
    if X == 1 -> one(X); true -> two() end,
    receive
        {Ref, Reply} -> Reply
    after 10 * step(Ref) -> late(X)
    end.

guarded(F) ->
    try F(1) of
        {ok, A} -> A
    catch
        throw:{E, _} -> E;
        _:R:Stack -> trace(R, Stack)
    after
        close(F)
    end,
    catch last(F).

chain(X) ->
    maybe
        {ok, A} ?= first(X),
        second(A)
    else
        {error, Why} -> Why
    end.
"##;
    let flow = record("flow.erl", body);
    holds(&flow, &[
        r#"["b"],["a",3,["V"],["c",0,0,[["n","Ref"]]],0],["x",3,["n","V"]],["x",3,["c",1,0,[["n","V"]]]],["e"],["j"],["a",2,["X"],["c",2,0,[["n","V"]]],0]"#,
        r#"["x",6,["c",3,0,[["n","X"]]]],["e"],["x",6,["c",4,0,[]]],["j"]"#,
        r#"["a",8,["Ref","Reply"],0,0],["e"],["x",9,["c",5,0,[["n","Ref"]]]],["j"]"#,
        r#"["a",14,["A"],["c",0,0,[0]],0],["x",14,["n","A"]],["j"],["e"],["a",16,["E"],0,0]"#,
        r#"["a",17,["R","Stack"],0,0],["x",17,["c",1,0,[["n","R"],["n","Stack"]]]],["e"],["x",19,["c",2,0,[["n","F"]]]],["j"]"#,
        r#"["a",25,["A"],["c",0,0,[["n","X"]]],0],["e"],["a",28,["Why"],0,0],["j"]"#,
    ]);
}

#[test]
fn texts_binaries_and_functions_without_a_name() {
    let body = r##"-moduledoc """
start(Owner) starts it. -> "
""".
f(L, <<Size:8, Bin:Size/binary, _/bits>>) ->
    A = [g(X, Y) || {X, Y} <- L, X =/= $', Y > 16#ff],
    B = << <<C:8>> || <<C:16>> <= Bin >>,
    M = #{key => h(A), B := 1.5e-3},
    Up = fun(E) -> E + 1 end,
    Loop = fun Go(0) -> done; Go(N) -> Go(N - 1) end,
    Go(Up),
    M#{key := Loop}.

type(T) :: any.
k() -> fun m:run/2, fun ?MODULE:f/2, Mod:go(1), (pick())(2), $\x{41}, "a" "b", ?LINE.
"##;
    let text = record("text.erl", body);
    holds(&text, &[
        r#"["a",4,["Size","Bin"],0,0]"#,
        r#"["a",5,["X","Y"],["n","L"],0],["x",5,["n","X"]],["x",5,["n","Y"]],["a",5,["A"],["c",0,0,[["n","X"],["n","Y"]]],0]"#,
        r#"["a",6,["C"],["n","Bin"],0],["a",6,["B"],["n","C"],0]"#,
        r#"["a",7,["M"],["m",[["c",1,0,[["n","A"]]],["n","B"]]],0]"#,
        r#"["a",8,["Up"],["n","E"],0]"#,
        r#"["Go",9,"text.erl:Go",null,0]"#,
        r#"["x",14,["n","m.run"]],["x",14,["n","f"]],["x",14,["c",0,["n","Mod"],[0]]],["x",14,["c",1,0,[]]]"#,
    ]);
    assert!(!text.contains(r#"["start""#), "a text calls nothing:\n{text}");
}

#[test]
fn a_macro_stands_before_code_or_for_a_name() {
    let body = r##"-module(probe).
?MODULE() -> ok.
f(X) ->
    ?line case g(X) of
        #{a := B} -> ?LOG("a" ?SEP, [B])
    end,
    #?REC{a = X},
    ok = ?CHECK(=:=, h(X), 1).
g(M) when M#{b := 7} =/= q; M =/= p -> [$'|h(M)].
"##;
    let probe = record("probe.erl", body);
    holds(&probe, &[
        r#""name":"MODULE""#,
        r#"["a",5,["B"],["c",0,0,[["n","X"]]],0]"#,
        r#"["LOG",5,null,null,0]"#,
        r#"["CHECK",8,null,null,0],["h",8,null,null,0]"#,
        r#"["x",9,["n","M"]]"#,
        r#"["r",9,["c",0,0,[["n","M"]]]]"#,
    ]);
}

#[test]
fn a_template_of_a_module_is_read_between_its_marks() {
    let body = "<<Head\n-module(probe).\n-vsn(~s).\nHead>>\n<<Rest f/1 >>\nf(X) ->\n    g(X).\n";
    holds(&record("template.erl", body), &[r#""name":"f""#, r#"["g",7"#]);
}

#[test]
fn a_call_reaches_the_module_and_the_header_it_names() {
    let dir = std::env::temp_dir().join(format!("rg-erlang-{}-modules", std::process::id()));
    std::fs::create_dir_all(dir.join("include")).expect("a temporary directory");
    let files = [
        ("a.erl", "-module(a).\n-include(\"include/b.hrl\").\nf() -> b:g(1), help(2).\n"),
        ("b.erl", "-module(b).\n-export([g/1]).\ng(X) -> X.\n"),
        ("include/b.hrl", "help(X) -> X.\n"),
    ];
    for (name, text) in files {
        std::fs::write(dir.join(name), text).expect("the sample is written");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
        .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", "--stdout"])
        .output()
        .expect("the binary runs");
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    let graph = String::from_utf8(out.stdout).expect("UTF-8 output");
    holds(&graph, &[
        r#""caller":"a.erl:f","callee":"b.erl:g""#,
        r#""caller":"a.erl:f","callee":"include/b.hrl:help""#,
    ]);
}

#[test]
fn template_placeholders_do_not_turn_following_attributes_into_calls() {
    let body = "##module\n\n-export([format_error/1]).\n\n##code\n\nformat_error(S) ->\n    io_lib:write_string(S).\n\n##eof\n";
    let parsed = record("template_mark.hrl", body);
    holds(&parsed, &[
        r#""name":"format_error","owner":"","file":"template_mark.hrl","line":7,"end_line":8,"kind":"function""#,
        r#""visibility":"public""#,
        r#"["io_lib.write_string",8"#,
    ]);
    assert!(!parsed.contains(r#"["export""#), "an attribute after a placeholder is no call:\n{parsed}");
}

#[test]
fn a_macro_clause_joins_the_named_function_that_follows() {
    let body = r##"-module(macro_first).
-export([name/1]).
-define(REC(Name), name(Name) -> Name).

?REC(one);
?REC(two);
name(N) -> h(N).
other(X) -> name(X).
"##;
    let parsed = record("macro_first.erl", body);
    holds(&parsed, &[
        r#""name":"name","owner":"","file":"macro_first.erl","line":5,"end_line":7,"kind":"function","lang":"ERL","params":["N"],"visibility":"public""#,
        r#"["r",7,["c",0,0,[["n","N"]]]]"#,
        r#"["h",7"#,
    ]);
    assert!(!parsed.contains(r#"["REC""#), "macro clauses are not calls:\n{parsed}");
}

#[test]
fn a_macro_export_names_the_matching_function() {
    let body = r##"-module(exported_macro).
-export([?MODULE/0, run/1]).
?MODULE() -> ok.
run(X) -> X.
"##;
    let parsed = record("exported_macro.erl", body);
    holds(&parsed, &[
        r#""name":"MODULE","owner":"","file":"exported_macro.erl","line":3,"end_line":3,"kind":"function","lang":"ERL","params":[],"visibility":"public""#,
        r#""name":"run","owner":"","file":"exported_macro.erl","line":4,"end_line":4,"kind":"function","lang":"ERL","params":["X"],"visibility":"public""#,
    ]);
}

#[test]
fn map_comprehensions_and_map_generators_bind_keys_and_values() {
    let body = r##"-module(maps_comp).
f(Map, Key) ->
    #{Key := Existing} = Map,
    A = #{K => transform(V) || K := V <- Map, V > 0},
    B = [combine(K, V) || K := V <:- Map],
    {Existing, A, B}.
"##;
    let parsed = record("maps_comp.erl", body);
    holds(&parsed, &[
        // Map pattern `#{Key := Existing} = Map` binds only Existing (Key is matched, not declared).
        r#"["a",3,["Existing"],["n","Map"],0]"#,
        // Map comprehension evaluates generator before body and binds both K and V.
        r#"["a",4,["K","V"],["n","Map"],0],["x",4,["n","V"]],["a",4,["A"],["m",[["n","K"],["c",0,0,[["n","V"]]]]],0]"#,
        // Strict map generator in list comprehension also binds both K and V.
        r#"["a",5,["K","V"],["n","Map"],0],["a",5,["B"],["c",1,0,[["n","K"],["n","V"]]],0]"#,
    ]);
    assert!(!parsed.contains(r#"["a",3,["Key""#), "map pattern key is not declared:\n{parsed}");
}

#[test]
fn module_alias_macros_resolve_remote_calls_and_imports() {
    let dir = std::env::temp_dir().join(format!("rg-erlang-{}-macro-mods", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    let files = [
        (
            "caller.erl",
            r##"-module(caller).
-define(WORKER, worker).
-define(SELF, ?MODULE).
-define(AMB, one).
-define(AMB, two).

run(X) ->
    ?WORKER:do_work(X),
    ?SELF:helper(X),
    ?AMB:uncertain(X),
    fun ?WORKER:do_work/1.

helper(Y) -> Y.
"##,
        ),
        (
            "worker.erl",
            "-module(worker).\n-export([do_work/1]).\ndo_work(X) -> X.\n",
        ),
    ];
    for (name, text) in files {
        std::fs::write(dir.join(name), text).expect("the sample is written");
    }
    let mut graphs = Vec::new();
    for reader in readers() {
        let out = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().expect("a UTF-8 path"), "--no-cache", reader, "--stdout"])
            .output()
            .expect("the binary runs");
        assert!(out.status.success(), "{reader} ends with {}", out.status);
        let full = String::from_utf8(out.stdout).expect("UTF-8 output");
        let rows = ["\"id\":", "\"module\":", "\"caller\":", "\"events\":"];
        let kept: Vec<&str> = full.lines().filter(|line| rows.iter().any(|row| line.contains(row))).collect();
        graphs.push(kept.join("\n"));
    }
    std::fs::remove_dir_all(&dir).expect("the directory is removed");
    assert!(graphs.windows(2).all(|pair| pair[0] == pair[1]), "the readers differ:\n{}", graphs.join("\n\n"));
    let graph = &graphs[0];
    holds(graph, &[
        r#""module":"worker","name":"","alias":"worker""#,
        r#""caller":"caller.erl:run","callee":"worker.erl:do_work""#,
        r#""caller":"caller.erl:run","callee":"caller.erl:helper""#,
        r#"["AMB.uncertain",10"#,
        r#"["n","worker.do_work"]"#,
    ]);
    assert!(!graph.contains(r#""module":"WORKER""#), "resolved macro should not emit WORKER module:\n{graph}");
    assert!(!graph.contains(r#""module":"SELF""#), "self macro should not emit SELF module:\n{graph}");
}

#[test]
fn erlang_calls_bind_to_their_arity() {
    let body = r##"-module(ar).
-export([f/0, f/1, run/2]).
f() -> zero.
f(X) -> X.
run(A, B) -> {f(), f(A), ar:f(B)}.
"##;
    let parsed = record("ar.erl", body);
    holds(&parsed, &[
        r#""id":"ar.erl:f","name":"f""#,
        r#""id":"ar.erl:f@4","name":"f""#,
    ]);
    assert_eq!(parsed.matches(r#""caller":"ar.erl:run","callee":"ar.erl:f""#).count(), 1, "f/0:\n{parsed}");
    assert_eq!(parsed.matches(r#""caller":"ar.erl:run","callee":"ar.erl:f@4""#).count(), 2, "f/1:\n{parsed}");
}

#[test]
fn native_record_defaults_record_calls() {
    let body = r##"-module(native_rec).
-record #vec{x = init(1), y = step(2)}.
-record(classic, {z = legacy(3)}).
"##;
    let parsed = record("native_rec.erl", body);
    holds(&parsed, &[
        r#"["init",2"#,
        r#"["step",2"#,
        r#"["legacy",3"#,
    ]);
}

#[test]
fn pattern_reads_record_binary_sizes_and_map_keys() {
    let body = r##"-module(pat_reads).
decode(Size, <<Data:Size/binary, Rest/binary>>, Map, Key) ->
    #{Key := Val} = Map,
    case Rest of
        <<Chunk:(chunk_len(Size))/binary>> -> {Data, Val, Chunk}
    end.
"##;
    let parsed = record("pat_reads.erl", body);
    holds(&parsed, &[
        // Function clause binary pattern reads `Size` and declares `Data`, `Rest`.
        r#"["x",2,["n","Size"]]"#,
        r#"["a",2,["Data","Rest"],0,0]"#,
        // Map pattern `#{Key := Val} = Map` reads `Key` and declares `Val`.
        r#"["x",3,["n","Key"]]"#,
        r#"["a",3,["Val"],["n","Map"],0]"#,
        // Case arm binary pattern evaluates `chunk_len(Size)` and declares `Chunk`.
        r#"["chunk_len",5,null,null,0]"#,
        r#"["a",5,["Chunk"],["n","Rest"],0]"#,
    ]);
    assert!(!parsed.contains(r#"["a",3,["Key""#), "map key is read, not declared:\n{parsed}");
}

#[test]
fn on_load_and_parse_transform_record_edges_and_imports() {
    let body = r##"-module(hooks).
-compile([export_all, {parse_transform, qlc}]).
-on_load(init_nif/0).

init_nif() -> ok.
init_nif(Arg) -> Arg.
"##;
    let parsed = record("hooks.erl", body);
    holds(&parsed, &[
        r#""module":"qlc","name":"","alias":"qlc""#,
        r#""caller":"hooks.erl:<module>","callee":"hooks.erl:init_nif""#,
        r#""name":"init_nif","owner":"","file":"hooks.erl","line":5,"end_line":5,"kind":"function","lang":"ERL","params":[],"visibility":"public""#,
    ]);
    assert!(
        !parsed.contains(r#""caller":"hooks.erl:<module>","callee":"hooks.erl:init_nif@6""#),
        "-on_load/0 must bind to arity 0:\n{parsed}"
    );
}

#[test]
fn dynamic_remote_function_variable_reads_callee_and_imports_module() {
    let body = r##"-module(dyn_call).
-define(TARGET, worker).

dispatch(Mod, Fun, Arg) ->
    lists:Fun(Arg),
    ?TARGET:Fun(Arg),
    Mod:Fun(Arg).
"##;
    let parsed = record("dyn_call.erl", body);
    holds(&parsed, &[
        r#""module":"lists","name":"","alias":"lists""#,
        r#""module":"worker","name":"","alias":"worker""#,
        r#"["x",5,["m",[["n","Fun"],["n","Arg"]]]]"#,
        r#"["x",6,["m",[["n","Fun"],["n","Arg"]]]]"#,
        r#"["r",7,["m",[["n","Mod"],["n","Fun"],["n","Arg"]]]]"#,
    ]);
    assert!(!parsed.contains(r#"["lists.Fun""#), "variable function must not emit static callee:\n{parsed}");
    assert!(!parsed.contains(r#"["Mod.Fun""#), "variable function must not emit static callee:\n{parsed}");
}

#[test]
fn mfa_dispatchers_record_static_targets_and_arity() {
    let body = r##"-module(mfa_demo).
-define(HELPER, remote_helper).
-export([run/3, worker/1, worker/2]).

run(Node, DynMod, DynFun) ->
    apply(other, foo, [Node, 1]),
    erlang:apply(?HELPER, bar, [Node]),
    spawn(?MODULE, worker, [get_x()]),
    spawn_link(Node, ?MODULE, worker, [Node, 2]),
    spawn_opt(other, opt_fn, [Node], [link]),
    spawn_request(Node, other, req_fn, [Node]),
    spawn_request(other, req_opt, [Node], []),
    proc_lib:spawn_link(?MODULE, worker, [Node]),
    proc_lib:start_link(other, init_fn, [Node], 5000),
    rpc:call(Node, remote_rpc, compute, [Node, 3]),
    rpc:multicall(remote_rpc, multi3, [Node]),
    rpc:multicall([Node], remote_rpc, multi4, [Node]),
    erpc:call(Node, remote_erpc, fetch, [Node]),
    timer:apply_after(100, ?HELPER, tick, []),
    timer:tc(other, bench, [Node]),
    apply(DynMod, foo, [Node]),
    apply(other, DynFun, [Node]),
    apply(other, dyn_args, Node).

get_x() -> 1.
worker(A) -> A.
worker(A, B) -> {A, B}.
"##;
    let parsed = record("mfa_demo.erl", body);
    holds(&parsed, &[
        // Static module imports recorded from MFA targets.
        r#""module":"other","name":"","alias":"other""#,
        r#""module":"remote_helper","name":"","alias":"remote_helper""#,
        r#""module":"remote_rpc","name":"","alias":"remote_rpc""#,
        r#""module":"remote_erpc","name":"","alias":"remote_erpc""#,
        // MFA target calls recorded alongside outer dispatchers.
        r#"["other.foo",6"#,
        r#"["remote_helper.bar",7"#,
        r#"["other.opt_fn",10"#,
        r#"["other.req_fn",11"#,
        r#"["other.req_opt",12"#,
        r#"["other.init_fn",14"#,
        r#"["remote_rpc.compute",15"#,
        r#"["remote_rpc.multi3",16"#,
        r#"["remote_rpc.multi4",17"#,
        r#"["remote_erpc.fetch",18"#,
        r#"["remote_helper.tick",19"#,
        r#"["other.bench",20"#,
        r#"["other.dyn_args",23"#,
    ]);
    // Exact arity resolution for self-module MFA calls: worker/1 (line 26) vs worker/2 (line 27).
    assert_eq!(
        parsed.matches(r#""caller":"mfa_demo.erl:run","callee":"mfa_demo.erl:worker""#).count(),
        2,
        "worker/1 called via spawn/3 and proc_lib:spawn_link/3:\n{parsed}"
    );
    assert_eq!(
        parsed.matches(r#""caller":"mfa_demo.erl:run","callee":"mfa_demo.erl:worker@27""#).count(),
        1,
        "worker/2 called via spawn_link/4:\n{parsed}"
    );
    // Nested argument call `get_x()` must be recorded exactly once (no double evaluation).
    assert_eq!(
        parsed.matches(r#"["get_x",8"#).count(),
        1,
        "nested MFA arg call must not be double-evaluated:\n{parsed}"
    );
    // Dynamic module or dynamic function must not emit fake static callees.
    assert!(!parsed.contains(r#"["DynMod.foo""#), "dynamic module must not emit static callee:\n{parsed}");
    assert!(!parsed.contains(r#"["other.DynFun""#), "dynamic function must not emit static callee:\n{parsed}");
}

#[test]
fn mfa_calls_resolve_across_modules_with_arity() {
    let dir = std::env::temp_dir().join(format!("rg-erlang-{}-mfa-mods", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("target.erl"),
        "-module(target).\n-export([work/1, work/2]).\nwork(X) -> X.\nwork(X, Y) -> {X, Y}.\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("caller.erl"),
        "-module(caller).\n-export([go/2]).\ngo(N, X) ->\n    rpc:call(N, target, work, [X]),\n    spawn(target, work, [X, 2]).\n",
    )
    .unwrap();
    for flag in ["--lexer", "--deep"] {
        let out = dir.join(format!("out{flag}"));
        let run = Command::new(env!("CARGO_BIN_EXE_rust-graph"))
            .args(["build", dir.to_str().unwrap(), "--out", out.to_str().unwrap(), "--no-cache", flag])
            .output()
            .unwrap();
        assert!(run.status.success(), "{flag}: {}", String::from_utf8_lossy(&run.stderr));
        let graph = std::fs::read_to_string(out.join("graph.json")).unwrap();
        holds(&graph, &[
            r#""caller":"caller.erl:go","callee":"target.erl:work""#,
            r#""caller":"caller.erl:go","callee":"target.erl:work@4""#,
        ]);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
