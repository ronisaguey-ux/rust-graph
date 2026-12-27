# Zig: the remaining loss classes

State of 2026-12-27 on `corpus45/zig` (15,005 files: 1,020 of Zig, 12,146 of C, 1,826 of C++, 11 of
Objective-C and 2 of JavaScript, for the corpus holds the C headers and runtimes that ship with the
compiler). 114 files fall back, 1,248 before, with 184 loss rows in 81 files, 6,622 in 516 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/zig --no-cache --frce-report

| Fallbacks | before | now |
|:--|--:|--:|
| Zig | 0 | 0 |
| C | 660 | 43 |
| C++ | 587 | 70 |
| Objective-C | 1 | 1 |

## What the zero before was worth

No Zig file fell back before either, but only because a pass over the text wrote every name of a
statement and calls that the source does not hold, until nothing could be missing. With that pass off,
1,012 of the 1,020 files fell back. It is gone: a scanner cuts a file into tokens, both readers build
one tree from them, and the facts are written from the tree. On zls (42 files) the line reader found
1,250 call edges and the grammar, with that pass, 14,057. Both find the same 3,718 now, and 357 types
and 301 imports that neither had.

C and C++ still have such passes, `augment_c_r37` in `src/deep_facts/c.rs` and `augment_c` in
`src/deep_facts/go.rs`. This is what the corpus looks like without them:

| Fallbacks, all passes off | before | now |
|:--|--:|--:|
| Zig | 1,012 | 0 |
| C | 727 | 175 |
| C++ | 587 | 70 |
| Objective-C | 1 | 1 |
| Loss rows | 29,473 in 1,595 files | 279 in 213 files |

So 132 C files still rest on those passes, and no C++ file does. An audited build of the corpus takes
11 s and 269 MB without them, some 30 s and 1 GB with them. awk, PowerShell, Tcl, Clojure, shell and F#
have passes of the same kind.

## What remains in C

- 25 files need too many error nodes. 16 are no C under the name of a header: assembly (`asm.h`,
  `sysdep.h`, `asmacros.h`, `cet.h`, `assembly.h`, `vmparam.h`) and Fortran
  (`math-vector-fortran.h`). The others hold declarations made of macros, or C++ in a file that shows no
  sign of it (`trivial_awaitables.h`).
- `runtime.h`, `ras.h`: a macro opens an enumeration and gives it its name.
- `xmmintrin.h`: `#ifdef` cuts a call in two.
- `fcntl.h`, `bpf.h`, `d2d1effectauthor.h`: a macro is a member of a structure or of an interface.
- `shellapi.h`, `shlwapi.h`: `LWSTDAPIV_(int) f(LPCSTR text, ...)`.
- `srb.h`, `mi.h`, `richedit.h`, `winnt.h`, `wininet.h`, `stdio.h`, `setjmp.h`, `thread.c`,
  `wmemmove.c`, `gdtoaimp.h`: one line each.

## What remains in C++

- `concept a = requires { ... }`, `requires(T t) { { t = u } -> same_as<T>; }` and constraints with
  casts or arrays among their template arguments. Most of the headers of libc++ that fall back do so
  here.
- `{.__alignment_ = ...}`: braces that name the members they set.
- Constants whose value holds a call or `decltype` inside template arguments, or a lambda with template
  parameters of its own.
- `::new (&buffer) T(args...)`, and `operator` with a
  type for its name.
- 7 files need too many error nodes, among them `_mingw.h` and `windowsnumerics.impl.h`.

`listener.h` of `xpc` is the one file of Objective-C.

## What the facts leave out

- A C function with an old-style parameter list, `f(a) int a; { ... }`, makes no symbol. Its calls
  belong to the file.
- A type that a Zig function makes at compile time is known by the name of the function, whatever its
  arguments are.
- A method is found through the type of a variable, a field or a file. A value whose type only
  inference knows, such as the result of a call, leads nowhere.
