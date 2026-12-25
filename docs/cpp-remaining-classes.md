# C++: the remaining loss classes

State of 2026-12-24 on `corpus45/cpp` (514 files read, 125 of them as C++ and 383 as C):
**2 fallbacks**, 102 before. 1 loss row in 1 file, 55 in 14 files before. No C++ or C file
falls back.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/cpp --no-cache --frce-report

## What remains

| class | files | what it is |
| --- | ---: | --- |
| `CST_DEGRADED:recovery` | 1 | `curl/lib/optiontable.pl`, a Perl file: 103 error nodes. |
| `CST_MISSING_KIND:call` | 1 | `curl/appveyor.sh`, a shell file: `*.dll` in line 105 is no call, but the line reader takes it for one. |

Both belong to the Perl and shell readers. Nothing in them is C++.

## What the 102 were

- 78 of the 85 C++ files had too many error nodes, and 15 files were C. A C++ grammar that
  looks three tokens ahead cannot tell `a < b` from `a<b>`, `T x(y)` from a prototype, or a
  macro from a type.
- The others parsed, but the facts came from a scan of the source text beside the tree.

`cpp_shape.rs` therefore cuts a whole file into tokens, pairs its brackets and looks at each
item before the grammar does. What it finds goes into the token stream as marks without
text, and the grammar reads those. The text scan (about 1,000 lines) is gone: the tree says
what it had guessed.

## Other code

The same rules on C and C++ files of other corpora, none of which was used to find them
until the 40 of the Swift corpus were looked at:

| files | before | after |
| --- | ---: | ---: |
| C files of `corpus45/c` (1,847) | 10 | 0 |
| C++ files of `corpus45/swift` (242) | 164 | 28 |

The 28 are single causes: a variable that starts with a brace (`static const T name{...}`),
`x->T::~T()`, `decltype(...)::value`, a value that spans an `#if`, the size of a template.

## What the facts leave out

- Of an `#if` with branches that are pieces of a statement only the first is read. If each
  branch holds whole statements, all are.
- A macro is told by where it stands and how it is written. What it expands to is not known.
- Which overload a call means is not decided, except for constructors by the number of
  their arguments.
- A chain of 20,000 operators in one expression, or as many nested `if`, ends the process:
  the shared walk of values recurses. This was so before.

## Where the next attempt should start

At a variable that starts with a brace. The line reader takes the brace for a block, so it
loses the name and the calls in the value; `Parser::is_block` would have to know the head of
a C++ variable.
