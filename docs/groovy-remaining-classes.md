# Groovy: the remaining loss classes

State of 2026-12-25 on `corpus45/groovy` (745 files read): **0 fallbacks**, 337 before.
0 loss rows, 392 over 306 files before. On 535 files from elsewhere 1 falls back, 482 did.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/groovy --no-cache --frce-report

## What remains

| class | files | what it is |
| --- | ---: | --- |
| malformed input | 1 of 535 elsewhere | The fixture `groovy_broken.groovy`, broken on purpose. |

A file cut in two still falls back when more than one node in a hundred is an error.
Of 1,500 files made by cutting and splicing the corpus 764 do, 997 did.

## What the 337 were

- 97 files had error nodes, 727 in all: slashy strings, `[:]`, commands of several words.
- 306 lost a fact. The line reader and the walk each guessed where a call without
  brackets ends (`implementation project(':a')`, `sh 'x'`), whether a `{` opens a block or
  a closure, and whether the code in `"${f(a)}"` runs.

What a token is in Groovy depends on what stands before it. A `/` divides or opens a
string, a `{` opens a block, a closure or the body of a type, a line break ends a
statement unless the next line begins with a dot. `groovy_tokens.rs` settles each by the
token before it, or looks ahead once, and both readers start from its tokens. They build
one tree, and one writer records it.

`def x = 1` is a variable now, not a function named `x`, so the corpus has 6,782 symbols
instead of 10,794. `def f = { ... }` still is a function. The facts hold 44,491 calls
instead of 39,885. 6,920 find a target and 7,291 did: 1,544 of those are gone, nearly all
of them variables and stubs (`Mock`) taken for definitions, and 1,193 are new.

## What the facts leave out

- The values of an `enum`. What their arguments call is recorded.
- Macros and what a build plugin adds: `task a { }` is a call of `task`, not a symbol.
- The columns of a `where:` table. A row is recorded as the values between the bars.
- `println [a]` is read as an index, as Groovy itself reads it.
- `x.name` is a read of a field, though it may run `getName()`.

## Where the next attempt should start

At calls on objects without a type. A call finds a method of the same name in a class
without a name, which may be the wrong one, and `it.getX()` in a closure finds none.
