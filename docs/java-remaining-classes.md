# Java: the remaining loss classes

State of 2026-12-24 on `corpus45/java` (4,423 `.java` files read): **0 fallbacks**, 209 before.
0 loss rows, 368 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/java --no-cache --stdout

## What the 209 were

- The line reader had two passes over raw lines behind its parser. They took words of
  comments and strings for classes, methods and calls. Both are deleted, and the parser
  reads what they were there for.
- The package had two copies of the Java grammar, and the tests ran on the one it did not
  compile. That copy is deleted.
- The line reader took a word in front of a group for a callee where Java has none: an
  enum constant, a cast, a record pattern, `synchronized (x)`, a component of a record.
- A statement in front of a block (`if (a) try {`, `for (…) synchronized (x) {`) lost its
  own header, and a `for` or `try` did not bind the names it declares.
- The tree reader did not walk the arguments of enum constants, labels, locks and `>>>=`.
- The guard paired a row with the first like it. Of three `if (x != 0) b.add(x);` in a
  row, two asked for the same one.

## Other code

The same build on files outside the corpus, 3,000 picked at random for each row. No rule
was written from the last one.

| files | before | after |
| --- | ---: | ---: |
| set A | 42 | 0 |
| set B | 92 | 3 |
| set C | 63 | 0 |
| set E | 63 | 0 |
| set F | 82 | 1 |

The 3 are fixtures of this repository that are wrong on purpose (`fixtures/java/malformed`).
The 1 is the class below.

## What remains

`return switch (x) { … } + line.text();`: the line reader ends the statement at the brace
and writes `line.text()` as one of its own. The tree has it in the value of the `return`.

## What the facts leave out

- The tree reader writes the events of a block in the order it walks, which is not always
  the order of the source, and no `j` behind a block. Go does the same.
- `int a = f(), b = g();` is one event that names both, in both readers.
- After `v = new T() { … }.next()` with a body of more than 4,096 tokens, the line reader
  still takes `v` for a `T`: it looks no further for the closing brace.
- An enum with 4,000 constants that have a body each, or 4,000 anonymous classes on one
  line, takes more than ten seconds in both readers. This was so before.

## Where the next attempt should start

At a `switch` that is an operand. The line reader has to know at the closing brace that
the statement in front of it was a value and goes on.
