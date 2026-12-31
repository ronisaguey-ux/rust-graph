//! Zig facts: what the token reader and the CST write for the same source, and
//! that the audit finds nothing the CST lost.
//!
//! Run with `cargo test --features "deep parser" --test facts_zig`.
#![cfg(all(feature = "deep", feature = "parser"))]

use std::process::Command;

/// The rows of the graph of `files`, read by `reader`. The default reader
/// compares both and falls back to the tokens if the tree lost a fact.
fn build(name: &str, files: &[(&str, &str)], reader: Option<&str>) -> String {
    let folder = format!("rg-zig-{}-{name}{}", std::process::id(), reader.unwrap_or("--both"));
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
    all(name, &[("a.zig", body)], facts, absent);
}

#[test]
fn a_type_has_the_name_it_is_stored_under() {
    let body = r##"const std = @import("std");
pub const Deep = @import("lib.zig").Inner.Deep;
usingnamespace @import("rest.zig");
pub const Point = struct {
    x: u32,
    items: std.ArrayList(u8) = .empty,
    const Self = @This();
    const Flag = enum(u8) { on = 1, off = first(), _ };
    pub fn init(x: u32) Point { return .{ .x = x }; }
    pub fn move(point: *Point, by: u32) !void { try point.check(by); point.x += by; }
    fn check(self: Self, by: u32) !void { _ = .{ self, by }; }
};
pub fn List(comptime T: type) type {
    return struct {
        first: ?T,
        pub fn len(self: @This()) usize { return self.first.?.size(); }
    };
}
test "a point moves" {
    var point: Point = .init(1);
    try point.move(2);
}
extern "c" fn puts(text: [*:0]const u8) c_int;
"##;
    let lib = "pub const Inner = struct { pub const Deep = struct {}; };\n";
    let files = [("a.zig", body), ("lib.zig", lib), ("rest.zig", "pub fn rest() void {}\n")];
    let facts = [
        r#""name":"Point","owner":"","file":"a.zig","line":4,"end_line":12,"kind":"class","lang":"ZIG","params":[],"visibility":"public""#,
        r#""name":"Flag","owner":"Point","file":"a.zig","line":8,"end_line":8,"kind":"class""#,
        r#""name":"move","owner":"Point","file":"a.zig","line":10,"end_line":10,"kind":"function","lang":"ZIG","params":["by"],"visibility":"public""#,
        r#""name":"check","owner":"Point","file":"a.zig","line":11,"end_line":11,"kind":"function","lang":"ZIG","params":["by"]}"#,
        r#""name":"List","owner":"","file":"a.zig","line":13,"end_line":18,"kind":"function""#,
        r#""name":"List","owner":"","file":"a.zig","line":14,"end_line":17,"kind":"class""#,
        r#""name":"len","owner":"List","file":"a.zig","line":16,"end_line":16,"kind":"function""#,
        r#""name":"test a point moves","owner":"","file":"a.zig","line":19,"end_line":22,"kind":"function""#,
        r#""name":"puts","owner":"","file":"a.zig","line":23,"end_line":23,"kind":"function","lang":"ZIG","params":["text"]"#,
        r#""line":2,"module":"./lib.zig","name":"Inner.Deep","alias":"Deep","star":false,"target":"lib.zig""#,
        r#""line":3,"module":"./rest.zig","name":"","alias":"","star":true,"target":"rest.zig""#,
        r#"["x",6,["c",0,["n","std"],[0]]],["a",6,["items"],["n","std.ArrayList.empty"],0],["x",8,["c",1,0,[]]]"#,
        r#"["a",10,["point"],["n","self"],0],["x",10,["c",0,["n","point"],[["n","by"]]]],["a",10,["point.x"],["n","by"],1]"#,
        r#"["Point.init",20,"a.zig:Point.init",null,0],["point.move",21,"a.zig:Point.move",null,0]"#,
        r#"["point.check",10,"a.zig:Point.check",null,0]"#,
        r#"["self.first.size",16,null,null,0]"#,
    ];
    all("types", &files, &facts, &[r#"["init",9"#, r#"["move",10"#, r#"["u32""#, r#"["@import""#]);
}

/// `statements` in the body of a function that starts in line 1.
fn function(statements: &str) -> String {
    format!("fn f(n: usize, xs: []const u8, job: *Job) !usize {{\n{statements}\n}}\n")
}

#[test]
fn a_name_is_bound_to_the_value_and_not_to_its_type() {
    let body = function(
        "const a: ?u8, var b = split(n);
const size: usize = if (n == 0) 1 else n;
const all = [_]u8{ n, size } ** 2;
const task = io.async(run, .{a});
@memcpy(got.*[0..n], @as([]u8, all));
const g: *align(1) const fn (?*anyopaque) c_long = @ptrFromInt(n);
return @intCast(task.await(io) + T{ .n = n }.n);",
    );
    let facts = [
        r#"["a",2,["a","b"],["c",0,0,[["n","n"]]],0],["a",3,["size"],["n","n"],0]"#,
        r#"["a",4,["all"],["m",[["n","n"],["n","size"]]],0],["a",5,["task"],["c",1,["n","io"],[["n","run"],["n","a"]]],0]"#,
        r#"["x",6,["c",2,0,[["n","got"],["c",3,0,[0,["n","all"]]]]]],["a",7,["g"],["c",4,0,[["n","n"]]],0]"#,
        r#"["r",8,["c",5,0,[["m",[["c",6,["n","task"],[["n","io"]]],["c",7,0,[["k","n",["n","n"]]]]]]]]]"#,
        r#"["io.async",5,null,null,0],["@memcpy",6,null,null,0],["@as",6,null,null,0],["@ptrFromInt",7,null,null,0],["@intCast",8"#,
    ];
    both("values", &body, &facts, &[r#"["c_long""#, r#"["n","u8"]"#]);
}

#[test]
fn branches_and_loops_open_blocks_and_bind_what_they_capture() {
    let body = function(
        "if (n > 1) g() else if (job.next()) |step| run(step) else |err| return err;
for (xs, 0..) |*x, i| x.* = i;
while (job.next()) |step| : (n += 1) run(step) else stop();
const got = job.wait() catch |err| switch (err) {
    error.Late, error.Early => |e| fail(e),
    else => return err,
};
const kind = blk: {
    if (n == 2) break :blk xs[0..n];
    break :blk job.kind;
};
errdefer |err| log(err);",
    );
    let facts = [
        r#"["x",2,["n","n"]],["b"],["x",2,["c",0,0,[]]],["e"],["a",2,["step"],["c",1,["n","job"],[]],0],["x",2,["c",2,0,[["n","step"]]]],["e"],["f"],["a",2,["err"],0,0],["r",2,["n","err"]],["j"]"#,
        r#"["a",3,["x"],["n","xs"],0],["a",3,["i"],0,0],["b"],["a",3,["x"],["n","i"],0],["j"]"#,
        r#"["a",4,["step"],["c",3,["n","job"],[]],0],["b"],["x",4,["c",4,0,[["n","step"]]]],["a",4,["n"],0,1],["j"],["x",4,["c",5,0,[]]]"#,
        r#"["x",6,["n","err"]],["b"],["a",6,["e"],["n","err"],0],["e"],["f"],["r",7,["n","err"]],["j"]"#,
        r#"["a",5,["got"],["m",[["c",6,["n","job"],[]],["c",7,0,[["n","e"]]]]],0]"#,
        r#"["a",9,["kind"],["m",[["n","xs"],["n","job.kind"]]],0]"#,
        r#"["a",13,["err"],0,0],["x",13,["c",8,0,[["n","err"]]]]"#,
    ];
    both("blocks", &body, &facts, &[r#"["n","blk"]"#, r#"["Late""#, r#"["catch""#]);
}

#[test]
fn a_file_is_a_type_and_so_is_the_one_it_imports() {
    let server = "const Server = @This();
const Pool = @import(\"Pool.zig\");
const Node = Pool.Node;
pool: *Pool,
kind: Kind,
const Kind = enum { a, pub fn show(kind: Kind) void { _ = kind; } };
pub fn open(server: *Server, pool: *Pool, node: Node, other: Other) !Pool {
    server.close();
    pool.get();
    node.name();
    server.pool.get();
    server.kind.show();
    other.close();
    return .init(2);
}
fn close(self: *Server) void { self.stop(); }
fn stop(_: *Server) void {}
";
    let pool = "pub const Node = struct { pub fn name(self: Node) void { _ = self; } };
pub fn init(n: u8) @This() { _ = n; }
pub fn get(pool: *@This()) void { _ = pool; }
";
    let facts = [
        r#"["server.close",8,"Server.zig:close",null,0],["pool.get",9,"Pool.zig:get",null,0],["node.name",10,"Pool.zig:Node.name",null,0]"#,
        r#"["server.pool.get",11,"Pool.zig:get",null,0],["server.kind.show",12,"Server.zig:Kind.show",null,0]"#,
        r#"["other.close",13,null,null,0],["Pool.init",14,"Pool.zig:init",null,0]"#,
        r#"["self.stop",16,"Server.zig:stop",null,0]"#,
    ];
    all("files", &[("Server.zig", server), ("Pool.zig", pool)], &facts, &[]);
}

#[test]
fn strings_and_assembly_name_only_what_they_read() {
    let body = r##"const text =
    \\fn no(a: u8) { call(a); }
    // of the text
    \\ "end
;
const quote = '\'';
const @"a b" = @"c d".run('{');
fn asm_it(n: usize) usize {
    return asm volatile ("syscall"
        : [ret] "={rax}" (-> usize),
        : [number] "{rax}" (n),
        : .{ .rcx = true, .r11 = true }
    );
}
"##;
    let facts = [
        r#"["a",1,["text"],0,0],["a",6,["quote"],0,0],["a",7,["a b"],["c",0,["n","c d"],[0]],0]"#,
        r#""name":"asm_it","owner":"","file":"a.zig","line":8,"end_line":14,"kind":"function""#,
        r#"["r",9,["n","n"]]"#,
    ];
    both("strings", body, &facts, &[r#""name":"no""#, r#"["call""#, r#"["asm""#]);
}

/// Each `else if` stands in the one before it, so a reader that follows them
/// down runs out of depth.
#[test]
fn a_long_chain_of_else_if_is_read_to_its_end() {
    let arms: String = (0..600).map(|at| format!("if (n == {at}) g{at}() else ")).collect();
    let body = function(&format!("{arms}last();\nafter();"));
    both("chain", &body, &[r#"["g599",2,"#, r#"["last",2,"#, r#"["after",3,"#], &[]);
}

#[test]
fn bitpack_containers_parse_as_types() {
    let body = r##"const std = @import("std");
const timespec = std.c.timespec;
pub extern "c" fn park(
    flags: bitpack struct(u32) {
        abstime: bool = false,
        unused: u31 = 0,
    },
    ts: ?*timespec,
) c_int;
test "nested bitpack" {
    _ = bitpack struct {
        a: u8,
        d: bitpack union {
            x: u16,
            y: i16,
        },
    };
}
"##;
    let facts = [
        r#""name":"park","owner":"","file":"a.zig","line":3,"end_line":9,"kind":"function""#,
        r#""params":["flags","ts"]"#,
    ];
    both("bitpack", body, &facts, &[r#"["n","bitpack"]"#]);
}

#[test]
fn a_field_whose_type_is_a_switch_reads_its_calls() {
    let body = r##"nesting_stack: switch (safety_checks) {
    .checked_to_fixed_depth => |fixed_buffer_size| [BitStack.numBitsToNumBytes(fixed_buffer_size)]u8,
    .assumed_correct => void,
} = switch (safety_checks) {
    .checked_to_fixed_depth => @splat(0),
    .assumed_correct => {},
},
"##;
    let facts = [
        r#"["BitStack.numBitsToNumBytes",2,"#,
        r#"["@splat",5,"#,
        r#"["a",1,["nesting_stack"],"#,
    ];
    both("switch_field", body, &facts, &[]);
}

#[test]
fn a_parameter_whose_type_is_a_switch_keeps_its_name() {
    let body = r##"pub fn isAtLeast(
    os: Os,
    comptime tag: Tag,
    ver: switch (tag.versionRangeTag()) {
        .semver => SemanticVersion,
        .windows => WindowsVersion,
    },
) ?bool {
    _ = os;
    return check(ver);
}
"##;
    let facts = [
        r#""name":"isAtLeast","owner":"","file":"a.zig","line":1,"end_line":11,"kind":"function","lang":"ZIG","params":["os","tag","ver"],"visibility":"public""#,
        r#"["tag.versionRangeTag",4,"#,
        r#"["check",10,"#,
    ];
    both("switch_param", body, &facts, &[]);
}

#[test]
fn builtin_identifier_fields_and_commented_multiline_strings_parse_cleanly() {
    let body = r##"pub const StreamFlags = bitpack struct(u16) {
    null: u8 = 0,
    check: Check,
    reserved: u4 = 0,
};
pub fn boot(tag: Tag, true: bool) void {
    _ = switch (tag) {
        .a => if (true)
            \\ move $fp, $zero
            // middle comment inside multiline string
            \\ jr $t9
        else
            \\ nop
            // another middle comment
            \\ ret
        ,
    };
    after();
}
"##;
    let facts = [
        r#""name":"StreamFlags","owner":"","file":"a.zig","line":1,"end_line":5,"kind":"class""#,
        r#"["a",2,["null"],0,0]"#,
        r#""name":"boot","owner":"","file":"a.zig","line":6,"end_line":19,"kind":"function","lang":"ZIG","params":["tag","true"],"visibility":"public""#,
        r#"["after",18,"#,
    ];
    both("builtin_field_and_multiline_str", body, &facts, &[]);
}

#[test]
fn switch_arms_bind_all_captured_names() {
    let body = function(
        "switch (job.kind) {
    .a, .b => |_, tag| run(tag),
    inline else => |payload, method| dispatch(method, payload),
}",
    );
    let facts = [
        r#"["a",3,["tag"],["n","job.kind"],0],["x",3,["c",0,0,[["n","tag"]]]]"#,
        r#"["a",4,["payload","method"],["n","job.kind"],0],["x",4,["c",1,0,[["n","method"],["n","payload"]]]]"#,
    ];
    both("switch_multi_capture", &body, &facts, &[]);
}
