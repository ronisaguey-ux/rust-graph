# Python: the remaining loss classes

State of 2026-12-25 on `corpus45/python` (2,686 `.py` files read): **0 fallbacks**, 153
before. 0 loss rows, 191 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/python --no-cache --stdout

## What the 153 were

- The tree reader had two passes over raw lines behind its walk. They read calls out of
  headers a second time and out of class bases as if a class called its own name, and they
  gave the guard the line reader's mistakes to agree with. Both are deleted, and the walk
  reads defaults, annotations, bases, match subjects, case guards and `with` items.
- The line reader opened a suite at any control word. `match = f()`, `case = 1` and
  `f = lambda: 1; g()` have none: a header ends at its colon or is no header.
- `assert(x)`, `del(x)`, `in(x)` were calls, `(a or b).c = 1` wrote to `aorb.c`, and
  `=~`, `1. for` and `t"…"` were split at the wrong byte.
- The grammar did not take `f(*a or b)`, `with a() if c else b() as x`, `f = lambda: 1, 2`
  or the statements of Python 2 (`print "a", b`, `exec code in names`, `raise E, "text"`).
- A chain of operators was read as a nest. The 65th `+` of a table lost its first call.

## Other code

The same build on files outside the corpus, 3,000 picked at random for each row (about
2,850 are read). No rule was written from the last one.

| files | before | after | after, without ASN.1 |
| --- | ---: | ---: | ---: |
| set A | 85 | 1 | 0 |
| set B | 91 | 1 | 0 |
| set C | 96 | 2 | 0 |
| set D | 85 | 0 | 0 |
| set E | 89 | 0 | 0 |
| set F | 103 | 2 | 0 |
| set G | 102 | 2 | 0 |
| set H | 99 | 4 | 0 |

The files left are test data of Erlang's `asn1` application. They are named `.py` and hold
ASN.1 (`From DEFINITIONS ::= BEGIN`).

Python's own `ast` was the second opinion. Of the 383,516 calls with a name that it finds
in the corpus the graph lacks 9, and of the 317,222 in set H it lacks 1.

## What remains

Two forms still fall back in a small file. No file of the corpus or the eight sets does:

- `(a)[0](b)`: the line reader names the call `.call`, the tree `a`.
- Backticks and tuple parameters (`def f(a, (b, c)):`), which only Python 2 has, are error
  nodes. `py2_test_grammar.py` has 11 and stays under the limit.

In the others neither reader has the fact, so the guard is silent:

- `with a() as list(f())[0]:` a call inside the target of `as` (7 of the 9 calls).
- A module whose only calls are in defaults has its symbols written, but not those calls:
  a symbol without events is left out of the output (1 call).
- An identifier in full-width letters is not folded to its ASCII form (1 call).
- A field of an f-string that spans lines and holds a comment (Python 3.12) is an error
  node: `test_fstring.py`, 3 nodes.
- The resolver follows no star import (`tests/cli.rs`,
  `a_python_star_import_ends_at_its_line`). The facts are there.

## What the facts leave out

- The line reader reads no calls in headers, in `with` items behind the first, or in the
  target of an assignment. The tree has them all, so the guard lets it win.
- 4,000 adjacent f-strings in one value, or 4,000 calls nested in one another, take six to
  ten seconds in the guard. 4,000 members chained behind one name overflow the stack. Both
  were so before.

## Where the next attempt should start

At the rows both readers lack. The guard cannot see those; a parser outside this
repository can, as `ast` did here.
