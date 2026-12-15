const std = @import("std");

const Mode = enum {
    debug,
    release,
};

const default_mode: Mode = .debug;

fn pick(fallback: Mode) Mode {
    return .release;
}

pub fn main() !void {
    var mode: Mode = .debug;
    mode = pick(.release);
    std.debug.print("{s} {s}\n", .{ @tagName(mode), @tagName(default_mode) });
}
