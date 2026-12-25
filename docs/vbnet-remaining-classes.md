# Visual Basic: the remaining loss classes

State of 2026-12-25 on `corpus45/vbnet` (226 `.vb` files read): **0 fallbacks**, 152
before. 0 loss rows, 2,220 over 134 files before. On 17 `.vb` files from elsewhere 0
fall back, 7 did.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/vbnet --no-cache --frce-report

## What remains

| class | files | what it is |
| --- | ---: | --- |
| FreeBASIC in `.bas` | 67 of 100 | Another language with the same ending: `dim as T x`, `a->b`, `@a`, `print a; b`, `'' text` between a head and its parameters. 99 of the 100 fell back before. The corpus has no such file. |

A file cut in two still falls back when more than one node in a hundred is an error.
Of 1,200 files made by cutting and splicing the corpus 479 do, 1,037 did.

## What the 152 were

- 46 had error nodes, 975 in all: `Declare`, queries, lambdas with a body, statements
  after an `#Else`.
- 134 lost a fact, most of them an event. The line reader and three passes over the text
  each guessed values in their own way: `Return CType(a(i), B)` was the constant 0 to one
  and a call to the other, `MyBase.Dispose(a)` a list of names, `OrElse (a)` a call.

What a token is in Visual Basic depends on the statement around it. A line break ends a
statement, opens a block or means nothing, `=` stores or compares, `<` compares, opens an
attribute or starts XML. `visual_basic_tokens.rs` settles each by what stands before it, or
looks ahead once, and both readers start from its tokens. They build one tree, and one
writer records it.

A method is now named with its class (`c.g`, before `g`), as in C#, and a bare call in a
class means that class first. 3,146 calls of the corpus find their target. 3,117 did, but
518 of those were declarations taken for calls of themselves and 14 led to the wrong
method. The facts hold 17,583 calls instead of 30,942: conversions, operator words, array
elements, declarations and duplicates are none.

## What the facts leave out

- The second branch of an `#If`, when the two open or close a different number of blocks.
- `Handles a.b` behind a method. `AddHandler` is recorded as a store.
- The members of an `Enum`.
- `a(i)` where `a` is declared in another file: without its type it is taken for a call.
- What `Option`, `On Error` and `GoTo` do to the order of statements.

## Where the next attempt should start

At `Partial` classes over two files. A form keeps its controls in `a.Designer.vb`, so the
handlers in `a.vb` do not know the type of `Me.button`.
