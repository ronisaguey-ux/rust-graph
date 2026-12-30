# Awk: the remaining loss classes

State of 2026-12-28 on `corpus45/awk` (810 files: 748 of Awk, 46 of C and 16 of shell, for the corpus is
the source of gawk). 11 files fall back, 16 before, with 2 loss rows in 2 files, as before. No Awk file has a
loss row.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/awk --no-cache --frce-report

| Fallbacks | before | before, the passes over the text off | now |
|:--|--:|--:|--:|
| Awk | 13 | 150 | 9 |
| C | 1 | 1 | 0 |
| Shell | 2 | 2 | 2 |
| Loss rows | 2 | 303 | 2 |

The 300 files and 135 rows that the tables of this folder gave until now were older than the baseline.

## What the 13 before was worth

Little. Passes over the text wrote the names of a line again, so that few could be missing. With them off,
150 of the 748 Awk files fell back. They are gone, and nothing of their kind took their place: a scanner
cuts a file into tokens, both readers build one tree from them, and the facts are written from the tree.
739 of the 748 files parse with no error node.

Both readers write the same facts for every Awk file of the corpus but one, `nulinsrc.awk`, which is not a
valid program. Before, an audited build and `--deep` took them from the grammar and the passes, any other
build from the line reader:

| Awk files | before, line reader | before, grammar | now |
|:--|--:|--:|--:|
| Functions | 620 | 922 | 922 |
| Namespaces | 0 | 0 | 23 |
| Rows of edges | 2,548 | 8,348 | 2,782 |
| Imports | 0 | 0 | 21 |

Most of the edges that are not there now were calls of `gsub`, `split` and other functions of the language.
They led to a test of gawk that defines a function of that name to see it rejected. Such a call now leads
nowhere, for a program that defines one of these names does not run.

`@include` leads to a file, `@load` names a library, and `@namespace` names the functions behind it, so
`shop::price()` is found from another namespace. The graph of an audited build is 33 MB, where it was 54 MB;
that of a plain build is 4.4 MB, 4.2 MB before.

## What was wrong in C and in the shell

- C: `static enum { A, B } want = A;` lost the value.
- Shell: the line reader let the backslash of `'\'` keep the quote open, and the grammar had no body of a
  heredoc behind `cat <<EOF |`.

## What remains

- 9 Awk files that gawk itself rejects; its tests hold them for that: `eofsrc1a`, `eofsrc1b`, `getlnfa`,
  `nulinsrc`, `parseme`, `readbuf`, `synerr2`, `synerr3` and `unterm`. The grammar needs an error node in
  each, which is more than 1% of files this short.
- `cmdlinefsbacknl2.sh`: the shell facts are still read line by line from the text. The last line of a quoted
  Awk program, `}' | od | eval $SED`, looks like the start of a quote there, and the call of `eval` is lost.
- `localenl.sh`: the shell line reader takes the block of `|| { …; exit; }` for arguments of the command
  before it.

## What the facts leave out

- `@f(x)` resolves only when `f` is bound to a string literal; a dynamic function name leads to no function.
- What `system()` runs, or a command behind `|`, is a text.
- A name of an `-i` or `-f` option on the command line is not looked for.
