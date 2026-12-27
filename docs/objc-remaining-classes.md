# Objective-C: the remaining loss classes

State of 2026-12-27 on `corpus45/objective-c` (3,078 files: 2,481 read as Objective-C, the others C,
Swift, Lua, shell and C++). 11 files fall back, 59 before, with 8 loss rows, 66 before. Of the
Objective-C files 4 fall back, 36 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/objective-c --no-cache --frce-report

11 projects from outside the corpus (2,898 files: FLEX, fmdb, libextobjc, MacVim, Mantle, MJRefresh,
RestKit, Sequel Ace, Sparkle, Texture and YYKit) had 153 fallbacks and 139 loss rows. Now 14 fall back,
12 of them headers of MacVim, with 4 loss rows.

## What remains in Objective-C

- `DDTTYLogger.m`, twice: `[mColor s addObject:DDMakeColor(r, g, b)]` is a typing error in a branch
  that no platform compiles.
- `SentrySpan.m`: `#if` and `#else` each open the same brace. The line reader counts both, so the
  methods behind them do not end where they should.
- `MYAnonymousIdentity.m`: `#if` and `#else` inside a literal. The grammar reads one branch.
- `NSMutableArray-MultipleSort.h`: the line reader calls the type in `Result (*imp)(id, SEL, id);`.
- `EXTADTTest.m`: `ADT(Color, constructor(Red), ...)` declares types by a macro.

## What remains in the other files

- `lctype.h`, `ljumptab.h` and eight headers of MacVim are lists of macros, or hold declarations
  behind three and more of them.
- `html_blocks.h`, `ex_cmds.h` and `nv_cmds.h` have a table between `#if` lines, and the two readers
  put it on lines that are too far apart.
- `SentryCrashMonitor_CPPException.cpp` builds functions from macros with a body as an argument.
- Three shell scripts: `source "${X}/lib.sh"` and `source "${X}"`, whose path only the line reader
  records as an import, and a pipe inside `$(( ... ))`.

## What the fallbacks were

The walk wrote the calls of a message from the text of its line, and guessed the parts that the grammar
had left out: blocks, `@{...}` literals, casts, C functions behind a macro, and everything of
Objective-C++. The grammar reads them now, and the walk writes what the tree holds. The passes over the
text are gone.

## What the facts hold

- `[a b:c d:e]` is a call of `b:d:` with the receiver `a`. `a.b` and a C function that is handed on by
  its name are references, written as in C.
- `NS_ENUM(NSUInteger, Mode)` declares the type `Mode`. A function has its own name, not that of a
  macro before or behind it.
- `new T(x)` calls `T`, and so does `new (place) T(x)`. `delete x` is a use of `x`. Both are names in
  Objective-C, where `[a new]` and `- (void)delete;` are common.

## What the facts leave out

A method is named by the first part of its selector and does not know its class, and `@interface A`
makes no symbol. `[self go]` leads to the method `go`, but `[self go:x]` calls `go:` and finds no method
of that name.

The line reader gives the body of a function with an old-style parameter list, `f(a) int a; { ... }`, to
the file.
