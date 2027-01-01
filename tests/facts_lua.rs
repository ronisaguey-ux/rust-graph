//! Lua facts: what the line reader and the CST write for the same source, and
//! that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_lua`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-lua-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("a directory");
        std::fs::write(path, body).expect("the sample is written");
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

/// The CST reader is chosen for `files`, both readers write `facts`, and
/// neither writes one of `absent`.
#[track_caller]
fn all(name: &str, files: &[(&str, &str)], facts: &[&str], absent: &[&str]) {
    let audited = build(name, files, None);
    assert!(audited.contains(r#""fallbacks":0"#), "{name} falls back:\n{audited}");
    for reader in ["--lexer", "--deep"] {
        let graph = build(name, files, Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
        for fact in absent {
            assert!(!graph.contains(fact), "{reader} writes {fact} in:\n{graph}");
        }
    }
}

#[track_caller]
fn both(name: &str, body: &str, facts: &[&str], absent: &[&str]) {
    all(name, &[("a.lua", body)], facts, absent);
}

#[test]
fn a_table_of_functions_is_a_type() {
    let body = r##"#!/usr/bin/lua
-- not code: f(x) --[==[ nor ]==]
local M = { VERSION = 1 }
M.__index = M
local mt = { __index = M }
function M.new(a, ...)
  local self = setmetatable({ a = a }, mt)
  return self
end
function M:run() return self:step(1) end
M.step = function(self, n) return n end
local function hidden(x) return x end
local Sub = setmetatable({}, { __index = M })
function Sub.stop() end
return M
"##;
    let facts = [
        r#""name":"M","owner":"","file":"a.lua","line":3,"end_line":3,"kind":"class","lang":"LUA","params":[],"visibility":"public"}"#,
        r#""name":"new","owner":"M","file":"a.lua","line":6,"end_line":9,"kind":"function","lang":"LUA","params":["a","..."],"visibility":"public"}"#,
        r#""name":"step","owner":"M","file":"a.lua","line":11,"end_line":11,"kind":"function","lang":"LUA","params":["self","n"],"visibility":"public"}"#,
        r#""name":"hidden","owner":"","file":"a.lua","line":12,"end_line":12,"kind":"function","lang":"LUA","params":["x"]}"#,
        r#""name":"Sub","owner":"","file":"a.lua","line":13"#,
        r#"["self.step",10,"a.lua:M.step",null,0]"#,
        r#"["r",15,["n","M"]]"#,
    ];
    both("tables", body, &facts, &[r#"["f""#, r#""name":"end""#, r#""name":"self""#]);
}

#[test]
fn a_statement_ends_without_a_mark() {
    let body = r##"local function f(a, b)
  if a == 1 then a = 2; b = g(a) elseif b then h() else return a end
  for i, v in ipairs(a) do k(v) end
  repeat local x = a.b.c["d"](1) until x > #a or not b
  local s = [==[ if ]] then f() ]==] .. ("x"):rep(3)
  goto done
  a[i], b.c = b, m { n(1), key = o "p" }
  ::done::
  return a and b or {}
end
"##;
    let facts = [
        r#"["x",2,["n","a"]],["b"],["a",2,["a"],0,0],["a",2,["b"],["c",0,0,[["n","a"]]],0],["e"],["x",2,["n","b"]],["x",2,["c",1,0,[]]],["e"],["f"],["r",2,["n","a"]],["j"]"#,
        r#"["a",3,["i","v"],["c",2,0,[["n","a"]]],0]"#,
        r#"["a.b.c.d",4,null,null,0]"#,
        r#"["o",7,null,null,0]"#,
        r#"["r",9,["m",[["n","a"],["n","b"]]]]"#,
        r#""name":"f","owner":"","file":"a.lua","line":1,"end_line":10"#,
    ];
    both("statements", body, &facts, &[r#"["f",5"#, "done"]);
}

#[test]
fn a_function_without_a_name_runs_where_it_stands() {
    let body = r##"local function each(list)
  walk(list, function(item)
    save(item)
    return item.id
  end)
end
return {
  ["/cache/:key"] = {
    GET = function(self) return each(self) end,
  },
  before = each,
  each = each,
}
"##;
    let facts = [
        r#"["b"],["a",2,["item"],["n","list"],0],["x",3,["c",1,0,[["n","item"]]]],["j"],["x",2,["c",0,0,[["n","list"],["n","item.id"]]]]"#,
        r#""name":"each","owner":"","file":"a.lua","line":1,"end_line":6,"kind":"function","lang":"LUA","params":["list"],"visibility":"public"}"#,
        r#""name":"GET","owner":"<anonymous>@8","file":"a.lua","line":9"#,
        r#"["each",9,"a.lua:each",null,0]"#,
    ];
    both("closures", body, &facts, &[]);
}

#[test]
fn a_require_leads_to_what_the_module_returns() {
    let main = r##"local queue = require "app.queue"
local tools = require("app.tools")
local trim = tools.trim
local make = require "app.make"
local ok, extra = pcall(require, "app.extra")
local cjson = require "cjson"
local function run()
  local q = queue.new()
  q:push(1)
  q:size()
  trim(" ")
  tools.text.join()
  require("app.all").text.join()
  make(q)
  extra.go()
  cjson.encode(q)
  return require("app.tools").trim("x")
end
"##;
    let files = [
        ("app/main.lua", main),
        ("app/queue.lua", "local Base = require \"app.base\"\nlocal Q = setmetatable({}, { __index = Base })\nQ.__index = Q\nfunction Q.new() return setmetatable({}, Q) end\nfunction Q:push(x) end\nlocal function size() end\nreturn Q\n"),
        ("app/base.lua", "local B = {}\nfunction B:size() end\nreturn B\n"),
        ("app/tools/init.lua", "local function trim(s) return s end\nlocal M = { text = require \"app.text\" }\nM.trim = trim\nreturn M\n"),
        ("app/all.lua", "return { trim = function() end, text = require \"app.text\" }\n"),
        ("app/text.lua", "return { join = function() end }\n"),
        ("app/make.lua", "return function(q) end\n"),
        ("app/extra.lua", "local M = {}\nfunction M.go() end\nreturn M\n"),
        ("app/other/cjson.lua", "return { encode = function() end }\n"),
    ];
    let facts = [
        r#"["queue.new",8,"app/queue.lua:Q.new",null,0]"#,
        r#"["q.push",9,"app/queue.lua:Q.push",null,0]"#,
        r#"["q.size",10,"app/base.lua:B.size",null,0]"#,
        r#"["trim",11,"app/tools/init.lua:trim",null,0]"#,
        r#"["tools.text.join",12,"app/text.lua:default.join",null,0]"#,
        r#"["app.all.text.join",13,"app/text.lua:default.join",null,0]"#,
        r#"["make",14,"app/make.lua:default",null,0]"#,
        r#"["extra.go",15,"app/extra.lua:M.go",null,0]"#,
        r#"["cjson.encode",16,null,"cjson.encode",0]"#,
        r#"["app.tools.trim",17,"app/tools/init.lua:trim",null,0]"#,
    ];
    all("require", &files, &facts, &[]);
}

#[test]
fn damage_costs_only_what_it_stands_in() {
    let body = "end\nlocal function f(a)\n  local x = $ g(a) +\n  k(a))\nend\nfunction h() m(\"a) end\n";
    let facts = [
        r#""name":"f","owner":"","file":"a.lua","line":2,"end_line":5"#,
        r#"["g",3,null,null,0]"#,
        r#"["k",4,null,null,0]"#,
        r#""name":"h","owner":"","file":"a.lua","line":6"#,
    ];
    for reader in ["--lexer", "--deep"] {
        let graph = build("damage", &[("a.lua", body)], Some(reader));
        for fact in facts {
            assert!(graph.contains(fact), "{reader} writes no {fact} in:\n{graph}");
        }
    }
}

#[test]
fn global_and_goto_as_names_keep_following_calls() {
    let body = r##"local function bar(global, goto)
  local x = global
  foo(x)
  local y = goto
  baz(y)
  local z = global < x
  return global
end
global <const> G = 1
global function top()
  if G then goto done end
  ::done::
  return G
end
"##;
    let facts = [
        r#""name":"bar","owner":"","file":"a.lua","line":1,"end_line":8,"kind":"function","lang":"LUA","params":["global","goto"]}"#,
        r#"["foo",3,null,null,0]"#,
        r#"["baz",5,null,null,0]"#,
        r#"["a",2,["x"],["n","global"],0]"#,
        r#"["a",4,["y"],["n","goto"],0]"#,
        r#""name":"top","owner":"","file":"a.lua","line":10,"end_line":14,"kind":"function","lang":"LUA","params":[],"visibility":"public"}"#,
    ];
    both("global_goto_names", body, &facts, &[r#""name":"foo""#, r#""name":"baz""#, "done"]);
}

#[test]
fn a_function_that_returns_an_object_types_its_result() {
    let body = r##"local Q = {}
Q.__index = Q
function Q:push(x) end
local mt = { __index = Q }
local function connect()
  return setmetatable({}, mt)
end
local function wrap()
  local q = setmetatable({}, Q)
  return q
end
local a = connect()
a:push(1)
local b = wrap()
b:push(2)
local c = setmetatable({}, { __index = Q })
c:push(3)
return Q
"##;
    let facts = [
        r#"["a.push",13,"a.lua:Q.push",null,0]"#,
        r#"["b.push",15,"a.lua:Q.push",null,0]"#,
        r#"["c.push",17,"a.lua:Q.push",null,0]"#,
    ];
    both("returned_object", body, &facts, &[]);
}

#[test]
fn renamed_table_exports_and_aliases_resolve() {
    let phases = r##"local function new_phase(p) return p end
local function check_phase(p) return p end
return {
  new = new_phase,
  check = check_phase,
}
"##;
    let reports = r##"local _M = {}
local function send_report(x) return x end
_M.send = send_report
function _M.flush()
  return _M.send(1)
end
return _M
"##;
    let caller = r##"local phases = require "app.phases"
local check = phases.check
local reports = require "app.reports"
local function run()
  local p = phases.new(1)
  check(p)
  reports.send(p)
end
"##;
    let files = [
        ("app/phases.lua", phases),
        ("app/reports.lua", reports),
        ("app/caller.lua", caller),
    ];
    let facts = [
        r#""name":"new_phase","owner":"","file":"app/phases.lua","line":1,"end_line":1,"kind":"function","lang":"LUA","params":["p"],"visibility":"public"}"#,
        r#""name":"check_phase","owner":"","file":"app/phases.lua","line":2,"end_line":2,"kind":"function","lang":"LUA","params":["p"],"visibility":"public"}"#,
        r#""name":"send_report","owner":"","file":"app/reports.lua","line":2,"end_line":2,"kind":"function","lang":"LUA","params":["x"],"visibility":"public"}"#,
        r#"["_M.send",5,"app/reports.lua:send_report",null,0]"#,
        r#"["phases.new",5,"app/phases.lua:new_phase",null,0]"#,
        r#"["check",6,"app/phases.lua:check_phase",null,0]"#,
        r#"["reports.send",7,"app/reports.lua:send_report",null,0]"#,
    ];
    all("renamed_exports", &files, &facts, &[]);
}

#[test]
fn cross_file_makers_type_their_returned_objects() {
    let base = r##"local _M = {}
function _M.define(name)
  return setmetatable({ name = name }, { __index = _M })
end
function _M:enable(x) return x end
function _M.label() return "ok" end

local bulk_mt = {}
bulk_mt.__index = bulk_mt
function bulk_mt:add(item) return item end
function _M.new_bulk()
  return setmetatable({}, bulk_mt)
end
return _M
"##;
    let caller = r##"local base = require "app.base"
local define = base.define
local function run()
  local p = base.define("a")
  p:enable(1)
  local p2 = define("b")
  p2:enable(2)
  local b = base.new_bulk()
  b:add(3)
  local s = base.label()
  s:enable(4)
end
"##;
    let files = [
        ("app/base.lua", base),
        ("app/caller.lua", caller),
    ];
    let facts = [
        r#"["p.enable",5,"app/base.lua:_M.enable",null,0]"#,
        r#"["p2.enable",7,"app/base.lua:_M.enable",null,0]"#,
        r#"["b.add",9,"app/base.lua:bulk_mt.add",null,0]"#,
        r#"["s.enable",11,null,null,0]"#,
    ];
    all("cross_file_makers", &files, &facts, &[]);
}
