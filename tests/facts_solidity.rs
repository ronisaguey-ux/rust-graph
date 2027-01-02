//! Solidity facts: what the line reader and the CST write for the same source,
//! and that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_solidity`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the lines if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-solidity-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
    let dir = std::env::temp_dir().join(folder);
    std::fs::create_dir_all(&dir).expect("a temporary directory");
    for (file, body) in files {
        std::fs::write(dir.join(file), body).expect("the sample is written");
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
    all(name, &[("a.sol", body)], facts, absent);
}

#[test]
fn a_contract_owns_its_types_its_modifiers_and_its_functions() {
    let body = r##"pragma solidity ^0.8.20;
contract Vault is Base(1), lib.Guard {
    struct Entry { address who; uint256 amount; }
    error Denied(address who);
    event Paid(address indexed who);
    mapping(address => Entry[]) private entries;
    uint256 public total = 1 ether;
    modifier only(address who) { require(msg.sender == who, "no"); _; }
    constructor(uint256 a) Base(a) payable { total = a; }
    receive() external payable { emit Paid(msg.sender); }
    function pay(address payable to, function(uint) external f) public only(to) returns (bool ok) {
        if (total < 1) revert Denied(to);
        ok = true;
    }
}
function free(uint a) pure returns (uint) { return a > 0 ? a : free({a: a + 1}); }
"##;
    let facts = [
        r#""name":"Vault","owner":"","file":"a.sol","line":2,"end_line":15,"kind":"class","lang":"SOL","params":[],"bases":["lib.Guard","Base"],"visibility":"public""#,
        r#""name":"Entry","owner":"Vault","file":"a.sol","line":3,"end_line":3,"kind":"class""#,
        r#""name":"only","owner":"Vault","file":"a.sol","line":8,"end_line":8,"kind":"function","lang":"SOL","params":["who"]}"#,
        r#""name":"pay","owner":"Vault","file":"a.sol","line":11,"end_line":14,"kind":"function","lang":"SOL","params":["to","f"],"visibility":"public""#,
        r#"["x",2,["c",0,0,[0]]],["a",7,["total"],0,0]"#,
        r#"["x",8,["c",0,0,[["m",[["n","msg.sender"],["n","who"]]],0]]]"#,
        r#"["x",9,["c",0,0,[["n","a"]]]],["a",9,["total"],["n","a"],0]"#,
        r#"["Paid",10,"a.sol:Vault.Paid",null,0]"#,
        r#"["x",11,["c",0,0,[["n","to"]]]],["x",12,["n","total"]],["b"],["x",12,["c",1,0,[["n","to"]]]],["j"],["a",13,["ok"],0,0],["r",14,["n","ok"]]"#,
        r#"["only",11,"a.sol:Vault.only",null,0],["Denied",12,"a.sol:Vault.Denied",null,0]"#,
        r#"["r",16,["m",[["n","a"],["c",0,0,[["k","a",["n","a"]]]]]]]"#,
    ];
    both("contract", body, &facts, &[r#"["mapping""#, r#"["address""#, r#"["returns""#, r#"["revert""#, r#"["function""#]);
}

/// `statements` in the body of a function that starts in line 2.
fn function(statements: &str) -> String {
    format!("contract A {{\nfunction f(uint n) public {{\n{statements}\n}}\n}}\n")
}

#[test]
fn a_statement_writes_what_it_reads_and_calls() {
    let body = function(
        "Entry storage entry = entries[n][0];
(address who, , bytes memory data) = parse(n);
(ok, data) = who.call{value: n, gas: 1}(abi.encode(data[4:n]));
entry.sum += uint256(n) * type(uint256).max;
delete entries[n];
return this.g(payable(who), new uint[](n), hex\"00\" \"a\", 1 days);",
    );
    let facts = [
        r#"["a",3,["entry"],["n","entries"],0]"#,
        r#"["a",4,["who","data"],["c",0,0,[["n","n"]]],0]"#,
        r#"["a",5,["ok","data"],["c",1,["n","who"],[["c",2,["n","abi"],[["n","data"]]],["k","value",["n","n"]],["k","gas",0]]],0]"#,
        r#"["a",6,["entry.sum"],["n","n"],1],["a",7,["entries"],0,1],["r",8,["c",3,["n","self"],[["n","who"],["n","n"],0,0]]]"#,
        r#"["parse",4,null,null,0],["who.call",5,null,null,0],["abi.encode",5,null,null,0],["self.g",8,null,null,0]"#,
    ];
    both("statements", &body, &facts, &[r#"["uint256""#, r#"["type""#, r#"["payable""#]);
}

#[test]
fn branches_and_loops_open_blocks() {
    let body = function(
        "for (uint i = 0; i < n; i++) { r += i; }
while (n > 0) n--;
do { n++; } while (n < 9);
try this.g(n) returns (uint v) { r = v; } catch Error(string memory why) { h(why); } catch { r = 0; }
if (n > 1) r = 1; else r = n;
unchecked { r = n; }",
    );
    let facts = [
        r#"["a",3,["i"],0,0],["x",3,["m",[["n","i"],["n","n"]]]],["b"],["a",3,["r"],["n","i"],1],["x",3,["n","i"]],["j"]"#,
        r#"["x",4,["n","n"]],["b"],["x",4,["n","n"]],["j"],["b"],["x",5,["n","n"]],["j"],["x",5,["n","n"]]"#,
        r#"["b"],["a",6,["v"],["c",0,["n","self"],[["n","n"]]],0],["a",6,["r"],["n","v"],0],["e"],["a",6,["why"],0,0],["x",6,["c",1,0,[["n","why"]]]],["e"],["a",6,["r"],0,0],["j"]"#,
        r#"["x",7,["n","n"]],["b"],["a",7,["r"],0,0],["e"],["f"],["a",7,["r"],["n","n"],0],["j"],["a",8,["r"],["n","n"],0]"#,
    ];
    both("blocks", &body, &facts, &[r#"["Error""#, r#"["catch""#]);
}

#[test]
fn an_assembly_block_is_read_as_yul() {
    let body = function(
        "assembly (\"memory-safe\") {
let p, q := two(n)
for { let i := 0 } lt(i, n) { i := add(i, 1) } { mstore(add(p, i), q) }
switch p case 0 { r := q } default { revert(0, 0) }
function two(a) -> b, c { b := a leave }
}",
    );
    let facts = [
        r#"["a",4,["p","q"],["c",0,0,[["n","n"]]],0],["a",5,["i"],0,0],["x",5,["m",[["n","i"],["n","n"]]]],["b"]"#,
        r#"["x",5,["c",1,0,[["m",[["n","p"],["n","i"]]],["n","q"]]]],["a",5,["i"],["n","i"],0],["j"]"#,
        r#"["x",6,["n","p"]],["b"],["a",6,["r"],["n","q"],0],["e"],["f"],["x",6,["c",2,0,[0,0]]],["j"]"#,
        r#"["a",7,["b"],["n","a"],0],["r",7,["m",[["n","b"],["n","c"]]]]"#,
        r#"["two",4,"a.sol:two",null,0],["mstore",5,null,null,0],["revert",6,null,null,0]"#,
    ];
    both("assembly", &body, &facts, &[r#"["assembly""#, r#"["add""#, r#"["lt""#]);
}

#[test]
fn a_call_finds_a_base_and_a_library_in_other_files() {
    let files = [
        (
            "main.sol",
            "import {Base as Root, Paid} from \"./base.sol\";
import \"./all.sol\";
contract Main is Root, Guard {
using Safe for uint256;
using {twice} for uint256;
function f(uint256 a) public {
emit Paid(a);
super.g();
a.plus(1);
a.twice();
IBase(a).g();
check();
Other.plus(a, a);
}
}
",
        ),
        ("base.sol", "event Paid(uint256 a);\ncontract Base { function g() public virtual {} }\ninterface IBase { function g() external; }\n"),
        ("all.sol", "import \"./lib.sol\";\nimport \"./base.sol\";\n"),
        (
            "lib.sol",
            "library Safe { function plus(uint256 a, uint256 b) internal {} }
library Other { function plus(uint256 a, uint256 b) internal {} }
abstract contract Guard { function check() internal {} }
function twice(uint256 a) pure {}
",
        ),
    ];
    let facts = [
        r#""line":1,"module":"./base.sol","name":"Base","alias":"Root","star":false,"target":"base.sol""#,
        r#""line":2,"module":"./all.sol","name":"","alias":"","star":true,"target":"all.sol""#,
        r#"["Paid",7,"base.sol:Paid",null,1],["super.g",8,"base.sol:Base.g",null,0],["a.plus",9,"lib.sol:Safe.plus",null,0]"#,
        r#"["a.twice",10,"lib.sol:twice",null,0]"#,
        r#""callee":"base.sol:IBase.g","line":11"#,
        r#"["check",12,"lib.sol:Guard.check",null,0],["Other.plus",13,"lib.sol:Other.plus",null,0]"#,
    ];
    all("imports", &files, &facts, &[r#"["a.plus",9,null"#]);
}

#[test]
fn a_base_that_others_share_is_asked_after_them() {
    let files = [
        ("top.sol", "contract Top { function f() public virtual {} function g() public virtual {} }\n"),
        ("left.sol", "import \"./top.sol\";\ncontract Left is Top { function f() public virtual override { super.f(); } }\n"),
        ("right.sol", "import \"./top.sol\";\ncontract Right is Top { function g() public virtual override {} }\n"),
        ("main.sol", "import \"./left.sol\";\nimport \"./right.sol\";\ncontract Main is Left, Right {\nfunction f() public override(Left, Top) {\nsuper.f();\ng();\n}\n}\n"),
    ];
    let facts = [
        r#"["super.f",5,"left.sol:Left.f",null,0],["g",6,"right.sol:Right.g",null,0]"#,
        r#"["super.f",2,"top.sol:Top.f",null,0]"#,
        r#""callee":"left.sol:Left.f","line":4,"kind":"inherit""#,
    ];
    all("diamond", &files, &facts, &[]);
}

#[test]
fn self_parameter_resolves_attached_library_calls() {
    let files = [
        (
            "lib.sol",
            "library Arrays { function unsafeAccess(uint256[] storage arr, uint256 pos) internal pure returns (uint256) { return pos; } }
library Bytes { function slice(bytes memory data, uint256 start) internal pure returns (bytes memory) { return data; } }
",
        ),
        (
            "heap.sol",
            "import {Arrays, Bytes} from \"./lib.sol\";
library Heap {
    using Arrays for *;
    using Bytes for bytes;
    struct Tree { uint256[] tree; }
    function own() internal pure {}
    function pop(Tree storage self, bytes memory raw) internal pure {
        self.tree.unsafeAccess(0);
        raw.slice(1);
    }
    function trim(bytes memory self) internal pure {
        self.slice(1);
        this.own();
    }
}
",
        ),
    ];
    let facts = [
        r#"["self.tree.unsafeAccess",8,"lib.sol:Arrays.unsafeAccess",null,0]"#,
        r#"["raw.slice",9,"lib.sol:Bytes.slice",null,0]"#,
        r#"["self.slice",12,"lib.sol:Bytes.slice",null,0]"#,
        r#"["self.own",13,"heap.sol:Heap.own",null,0]"#,
    ];
    all("self_using_for", &files, &facts, &[r#"["self.tree.unsafeAccess",8,null"#, r#"["self.slice",12,null"#]);
}

#[test]
fn return_types_resolve_chained_calls_same_and_cross_file() {
    let files = [
        (
            "iface.sol",
            "interface IToken {
    function balanceOf(address owner) external view returns (uint256);
    function transfer(address to, uint256 amount) external returns (bool);
}
",
        ),
        (
            "base.sol",
            "import {IToken} from \"./iface.sol\";
abstract contract VaultBase {
    function token() public view virtual returns (IToken);
    function check(address who) public view returns (uint256) {
        return token().balanceOf(who);
    }
}
",
        ),
        (
            "child.sol",
            "import {VaultBase} from \"./base.sol\";
contract Vault is VaultBase {
    function send(address to, uint256 amt) external {
        token().transfer(to, amt);
    }
}
",
        ),
    ];
    let facts = [
        r#"[".balanceOf",5,"iface.sol:IToken.balanceOf",null,0]"#,
        r#"[".transfer",4,"iface.sol:IToken.transfer",null,0]"#,
    ];
    all("return_types", &files, &facts, &[r#"[".balanceOf",5,null"#, r#"[".transfer",4,null"#]);
}

#[test]
fn mapping_and_array_value_types_resolve_indexed_and_library_calls() {
    let files = [
        (
            "libs.sol",
            "interface IERC20 { function transfer(address to, uint256 amt) external; }
library Checkpoints {
    struct Trace160 { uint256 len; }
    function push(Trace160 storage self, uint256 key, uint160 val) internal {}
}
library Tick {
    struct Info { uint128 liq; }
    function update(mapping(int24 => Info) storage self, int24 tick) internal {}
}
library Position {
    struct Info { uint128 liq; }
    function update(mapping(bytes32 => Info) storage self, bytes32 key) internal {}
}
library Bytes { function slice(bytes memory data, uint256 start) internal pure returns (bytes memory) { return data; } }
library Memory {
    type Slice is bytes32;
    function slice(Slice s, uint256 offset) internal pure returns (Slice) { return s; }
}
",
        ),
        (
            "pool.sol",
            "import {IERC20, Checkpoints, Tick, Position, Bytes, Memory} from \"./libs.sol\";
contract Pool {
    using Checkpoints for Checkpoints.Trace160;
    using Tick for mapping(int24 => Tick.Info);
    using Position for mapping(bytes32 => Position.Info);
    using Bytes for *;
    using Memory for *;
    IERC20[] private tokens;
    mapping(address holder => Checkpoints.Trace160) private traces;
    mapping(int24 => Tick.Info) private ticks;
    function act(uint256 i, address to, int24 t, Memory.Slice item) external {
        tokens[i].transfer(to, 1);
        traces[to].push(1, 2);
        ticks.update(t);
        item.slice(0);
    }
}
",
        ),
    ];
    let facts = [
        r#"["tokens.transfer",12,"libs.sol:IERC20.transfer",null,0]"#,
        r#"["traces.push",13,"libs.sol:Checkpoints.push",null,0]"#,
        r#"["ticks.update",14,"libs.sol:Tick.update",null,0]"#,
        r#"["item.slice",15,"libs.sol:Memory.slice",null,0]"#,
    ];
    all(
        "mapping_array_using",
        &files,
        &facts,
        &[
            r#"["tokens.transfer",12,null"#,
            r#"["traces.push",13,null"#,
            r#"["ticks.update",14,null"#,
            r#"["item.slice",15,null"#,
        ],
    );
}

#[test]
fn scoped_param_types_do_not_clobber_across_functions() {
    let files = [
        (
            "tokens.sol",
            "interface IERC20 { function allowance(address owner, address spender) external view returns (uint256); }
interface IERC1363 { function transferAndCall(address to, uint256 value) external returns (bool); }
",
        ),
        (
            "helper.sol",
            "import {IERC20, IERC1363} from \"./tokens.sol\";
library Helper {
    function check(IERC20 token, address a, address b) internal view returns (uint256) {
        return token.allowance(a, b);
    }
    function send(IERC1363 token, address to, uint256 v) internal returns (bool) {
        return token.transferAndCall(to, v);
    }
}
",
        ),
    ];
    let facts = [
        r#"["token.allowance",4,"tokens.sol:IERC20.allowance",null,0]"#,
        r#"["token.transferAndCall",7,"tokens.sol:IERC1363.transferAndCall",null,0]"#,
    ];
    all("scoped_params", &files, &facts, &[r#"["token.allowance",4,null"#, r#"["token.transferAndCall",7,null"#]);
}
