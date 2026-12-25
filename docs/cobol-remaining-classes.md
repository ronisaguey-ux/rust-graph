# COBOL: the remaining loss classes

State of 2026-12-25 on `corpus45/cobol` (1,077 `.cbl`, `.cob` and `.cpy` files): **1
fallback**, 1,012 before. On 1,952 programs from elsewhere, nearly all out of the test
suite of GnuCOBOL, 12 fall back and 1,921 did. 0 loss rows on both; there were 22 and 176.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/cobol --no-cache --frce-report

The folder holds 2,499 other files, nearly all Java. 10 of those still
fall back, for their own readers: 5 shell, 4 SQL and 1 AWK.

## What remains

- `ExecSqlReplaceToken.cbl` has a text that is never closed, `'sometext, ',', '.')`. Two
  error nodes in 34 are more than one in a hundred.
- The 12 are programs that a compiler has to refuse: `ELSE` in an `EVALUATE`, a verb that
  is none, a bracket without its other half, the marks of a merge, texts with a stray `\`.
- Four more files of the corpus have an error node and are read all the same: `END-IF`
  without an `IF`, an `ELSE` whose `IF` comes out of a copybook, and a number that is cut
  in two by the end of a line.

## What the 1,012 were

998 had too many error nodes, 654,796 in 1,002 files. The old grammar did not know columns
or sentences. The numbers before column 7 and the labels after column 72 were code to it, a
text or a word that goes on in the next line was two, `PIC S9(4)V9(2)` was a call, and
`EXEC SQL` was COBOL. It knew no phrase, so the `ADD` after `AT END` ended the `READ`.

The layout is a matter of the whole file, so `cobol_lines.rs` settles it once: fixed or
free, labels or none, and which lines are comments, directives or go on. `cobol_scan.rs`
cuts the lines into words, texts and pictures, over the ends of lines where they go on.
`cobol_tokens.rs` says what each word is where it stands: a verb, the start of a phrase, a
paragraph, a name. Both readers start from its tokens, build one tree and record it with one
writer, so they write the same facts.

Of the calls 71,797 find their target on the corpus and 162 did before. The calls that are
gone were none: pictures, subscripts, `INTO (A)`, and words of comments.

## What the facts say

A program is a function, and its sections and paragraphs are functions that it owns.
`PERFORM`, `GO TO` and `INPUT PROCEDURE` call them, `CALL` calls a program, also of another
file. `CALL A` is read as `CALL 'B'` when `A` has the value `'B'` and no statement writes
it. A copybook is found in any case and with or without its extension.

## What the facts leave out

- `COPY` and `REPLACE` are not carried out. What `REPLACING` changes keeps the name it has
  in the copybook, and `:TAG:-NAME` is a name.
- A group and its fields are names of their own: `MOVE A TO B` says nothing of `C OF B`.
  Nor does a name of level 88 lead to the item it is a value of.
- A `CALL` may change what it is given by reference. It is read as given only.
- A paragraph runs on into the next one, and a program starts with its first. Of
  `PERFORM A THRU B` only `A` and `B` are called, not what stands between them.
- `SELECT` and `FD`: that a record is of a file, and that a file has a status.
- `ALTER`, `USE` and `CANCEL`, and the tables and columns of `EXEC SQL`.

## Where the next attempt should start

At the data division. With the levels of each item, a `MOVE` to a group could reach its
fields, `WRITE` its file, and a `CALL` the items of its program by position.
