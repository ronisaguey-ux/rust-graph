# Haskell: the remaining loss classes

State of 2026-12-24 on `corpus45/haskell` (761 `.hs` and `.lhs` files read): **1 fallback**,
155 before. No loss rows, 4 over 3 files before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/haskell --no-cache --frce-report

## What remains

| class | files | what it is |
| --- | ---: | --- |
| `CST_DEGRADED:recovery` | 1 | `GHC/IO/Encoding/Iconv.hs`: both branches of an `#if` write the end of the module header, and imports stand between them. Read one after the other, `( ) where` goes on with the import before it. The file is so short that one error node is more than 1% of it. The line reader's record is the same as the CST's. |

The rule for it would be a preprocessor that takes one branch. Then the other branch is
lost in every file that has one, so all branches are read as they stand.

## What the 155 were

- 152 had too many error nodes; 491 files had at least one. The old grammar cut a file into lines and knew no
  layout: a block that ends in the middle of a line, `if` in a `do`, GADTs, type
  applications, quotations, `\case` and guards in an `if` were all errors.
- 3 parsed well enough to be compared, and the two readers guessed names and calls from
  the source, each in its own way.

Haskell cannot be parsed one line at a time: a column opens and closes a block, and a
block also ends before a token it cannot go on with (`let x = 1 in x`). `haskell_tokens.rs`
runs that rule and hands out the ends of blocks as tokens, so the grammar has no choice
left that depends on a column. Both readers start from its tokens. They build one tree, and
one writer records it.

## What the facts leave out

- How tightly an operator holds is known for those of the language only. All others are
  between them.
- A bare name never leads to a method of an instance: the types choose it.
- The names in `hiding (...)` are not recorded, so a name that two open imports bring is
  left open even if one of them hides it.
- The fields of a record are parameters of its constructor, not functions. A field that
  is read is a call without a target.
- The names `T{..}` brings are not known, so each is a call.
- An operator with a dot in its name (`.:`) is no call.
- Code in quasi-quotes.

## Where the next attempt should start

At `hiding`. The import would have to say which names it leaves out, and
`Resolver::through` would skip it for those.
