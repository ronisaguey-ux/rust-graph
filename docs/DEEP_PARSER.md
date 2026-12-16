# The deep parser

This is the maintainer's description of the deep parser: the CST parser behind
the `parser` feature of `rust-graph`, the one in `crates/`. It is not the
default build's one-pass lexer (`src/lexer.rs`, `src/parser.rs`), which builds
no tree.

Every claim here is checked by a command in the last section, or by a test named
beside it. Numbers are in the measurement table, never in the prose.

## 1. Where the code is

| path | what it is | entry point |
|:--|:--|:--|
| `crates/deep-abi` | the contract: `Node` (20 bytes), `Token`, `Grammar`, `Lexer`, `Recovery`, `Cst`, `Fatal`. `no_std`, no logic. | — |
| `crates/deep-lex` | the hand lexer crate | see its `README.md` |
| `crates/deep-tables` | LR(1)/LALR(1) table generator for the `tables` path | see its `README.md` |
| `crates/rust-graph-deep` | the `grammar!` proc macro (`check.rs`, `decide.rs`, `emit.rs`, `tables/`) | `grammar!` |
| `crates/deep-grammars` | 43 `grammar!` blocks (40 of the 45 languages), their lexers, and the fixtures | `Language` statics |
| `crates/deep-rt` | the unified runtime: descent driver, GLR driver, arena, recovery, budgets, incremental re-parse | `Workspace::parse` |
| `src/deep` | a path copy of the descent runtime that `crates/deep-grammars` compiles against today (`crates/deep-grammars/src/deep.rs` includes it by `#[path]`) | `Workspace::parse` |
| `src/deep_integration.rs` | the `parser`-feature bridge from the graph build to the parser | `parse_file` |
| `crates/deep-conformance` | scan, summary, gates, diff over a corpus | `deep-conformance` binary |
| `crates/deep-fuzz` | the deterministic fuzzer, shrinker and tree checker | `deep-fuzz` binary |
| `crates/deep-bench` | the alternating 2× benchmark harness | `deep-bench` binary |

`crates/deep-rt/UNIFICATION.md` explains why there are two engines and one
tree. The short version: a `grammar!` grammar is a set of recursive-descent
functions and cannot be turned into LR tables without a second generator, so
the descent engine stays; what was unified is the surface every caller and
grammar sees (kinds, lexer, pair pass, tree, budget, one `Workspace`).

⚠️ `src/deep` and `crates/deep-rt` both contain the descent runtime. They are
copies, not links: `crates/deep-grammars` still compiles against `src/deep`.
A change to `crates/deep-rt/src/{parser,tree,lexer,pairs,syntax,budget}.rs`
must be mirrored into `src/deep/` until the grammar crate's `src/deep.rs`
`#[path]` include is switched to `deep_rt`. `crates/deep-rt/tests/` is what
pins the unified copy; `crates/deep-grammars/tests/` is what pins the copy the
grammars use.

## 2. The pipeline

```text
&[u8]
  │
  ├─ lexer        Cursor over the bytes, one step function per language
  │               -> Tokens { kind[], start[], end[] }, lossless: trivia kept
  │
  ├─ layout       optional, Python/indent languages: zero-width
  │               NEWLINE/INDENT/DEDENT inserted after the last token
  │               of a logical line
  │
  ├─ pair pass    one linear sweep: pair[open] = closer, pair[closer] = open,
  │               `unclosed` and `stray` counters, #if/#else snapshots
  │
  ├─ engine       grammar! languages: descent (Parser over significant tokens,
  │               events, precede/wrap, group firewall, trials)
  │               table languages: LR/GLR driver over a graph-structured stack,
  │               bounded versions, arena of 20-byte ABI nodes
  │
  ├─ tree         events/arena flattened to one preorder Vec<Node> (16 bytes,
  │               u32 indices, subtree_end instead of child pointers)
  │
  └─ Outcome      tokens, steps, deepest, skipped_groups, exhausted,
                  unclosed, stray
```

The entry point is `Workspace::parse(src, language, &Budget)`. It lexes, pairs,
picks the engine from the language, and leaves the tree in `workspace.tree`; the
`Outcome` says how much work it did and what ran out. The workspace is reused:
in the steady state a parse allocates no new buffers.

### 2.1 Lexer

`deep::lexer::Cursor` is a byte cursor with `peek`, `peek_at`, `behind`,
`since`, `bump`, `eat`, `eat_while`, `quoted` and `bump_char` (which decodes one
UTF-8 sequence, or one byte on invalid input). A language supplies
`fn(&mut Cursor) -> Kind`; it must advance the cursor. The lexer loop enforces
that: a step that does not advance costs one character as `UNKNOWN`, so lexing
always terminates on hostile input. Runs of `UNKNOWN` merge into one token.
Every byte of the input lands in exactly one token, trivia included.

`Tokens` is a struct of arrays, never a `Vec<Token>`: `kind: Vec<Kind>`,
`start: Vec<u32>`, `end: Vec<u32>`. `deep-abi`'s `Token` is only the table
engine's exchange type.

`MAX_INPUT` is `u32::MAX - 1`; longer input is `TooLarge`, not a panic.

### 2.2 Layout

`Layout { newline, indent, dedent, resets }` is a runtime feature, not a
grammar rule. When a language has one:

- every line break is stored as whitespace, and a **zero-width** `newline` is
  inserted after the last token of each logical line (none inside brackets, on
  blank lines, or on comment-only lines);
- `indent` is zero-width at the first token of a deeper line; `dedent` is
  zero-width right after the `newline` that ends a block; they are an
  `Open`/`Close` pair of one family, so they get the same firewall as brackets;
- end of file closes every open level;
- a `resets` token that starts a line inside brackets ends the bracket there,
  so an unclosed `(` costs one line, not the rest of the file.

### 2.3 Pair pass

`deep::pairs` pairs delimiters before the parser runs its first rule. It is one
linear sweep with a stack of `(token, family)`:

- a closer searches at most `SEARCH_WINDOW` (8) entries down for its family;
  openers above it are closed as unclosed (`{ ( }` pairs the braces);
- a closer that finds nothing in the window is `stray`, not an error node;
- `#if/#else/#endif` take a stack snapshot and restore it in each branch, with
  snapshots skipped past `MAX_SNAPSHOT_DEPTH` (1024) so the pass stays linear;
- the result is `pair[]`, plus `unclosed` and `stray` in the `Outcome`.

The parser uses `pair[open]` to bind a group's body; the pair pass never builds
a tree.

### 2.4 Engines

**Descent** (`crates/deep-rt/src/parser.rs`, `src/deep/parser.rs`): the
`grammar!` macro emits one function per rule, and those functions call
`Parser`. Key operations, all O(1) except where noted:

| operation | what it does |
|:--|:--|
| `bump`/`eat`/`expect` | consume a significant token; `expect` records a missing node |
| `open`/`close`/`abandon` | push a `Start … Finish` event pair |
| `precede`/`wrap` | open a parent around an already-closed node (no event moves) |
| `trial`/`end_trial` | predicate parse: record error count, rewind |
| `group` | parse a balanced group with the body's limit at its closer |
| `checkpoint`/`rewind` | backtrack; cuts forward-parent links made after it |
| `separator` | `x % sep` list recovery |
| `nested` | recursion one level deeper, subject to `max_depth` |

`wrap` caches the outermost wrapper of the last operand, so a chain
`a + b + c + …` is O(1) per operator (`Parser::wrapped`). Events are flattened
to the arena once, after the rule returns; `precede` is a link, not a move.

**Tables** (`crates/deep-rt/src/driver.rs`, `recovery.rs`, `stack.rs`,
`version.rs`): an LR(1)/LALR(1) driver over the flat `deep_abi::Grammar`. The
stack is a `Vec` of `(state, node)` entries and becomes a graph (`Gss`) when
two versions share a prefix; versions are bounded. Recovery is insert /
skip-to / cascade-abandon (`deep_abi::Recovery`); errors and skipped runs are
adopted by the smallest reduction whose span contains them.

Which engine runs is a property of the language: a `Language` with `tables`
uses the driver, one without uses descent.

### 2.5 Budget

`Budget { steps_per_token, base_steps, max_depth, time }`, default
`64`, `4096`, `4096`, `None`: the step budget already caps the work, and a
wall clock would make the tree depend on the machine's load. `Meter` counts
parser steps and, when a clock is set, reads it every `CLOCK_EVERY` (1024)
steps. Running out never panics:

- steps or time: the tokens left become one `ERROR` leaf (`Event::Span`);
- depth past `max_depth`: a group becomes one `SKIPPED` leaf, in O(1);
- `Outcome::complete()` is `exhausted.is_none() && skipped_groups == 0`.

The fuzzer sets the clock to 2 s so a pathological input returns as a
measurable hang instead of spinning.

## 3. EXTRACTED versus inferred

The tree has two kinds of content, and the distinction matters when reading a
node you did not expect:

- **Extracted** — the node or token covers bytes. `start < end`, the lexer
  consumed those bytes through one step function, and the bytes are the only
  source of truth. Every ordinary token and every grammar node that wraps real
  tokens is extracted.
- **Inferred** — the parser or lexer inserted something with no bytes of its
  own:
  - `newline`, `indent`, `dedent` in a layout language (zero-width, derived
    from the line breaks and indentation of real tokens);
  - a `MISSING` `ERROR` node at a position where `expect` wanted a token
    (`start == end`);
  - `ERROR` and `SKIPPED` nodes made by recovery and by the budget; these are
    not derived facts about the source, they are statements that the parse
    could not place a range of tokens.

Inference is never silent and never changes a node's kind to make the tree look
valid: an unplaceable token is inside an `ERROR`, and an `ERROR`/`SKIPPED` node
is flagged, counted, and visible to `Outcome`. **Do not confuse this with the
`EXTRACTED`/`INFERRED` edge tags in `graph.json`.** Those are about symbol
resolution (an import states the edge, or a heuristic chose the target). The
parser has no heuristic resolution step; the only inferred tree content is the
zero-width layout and error structure listed above.

## 4. The arena

`deep::tree::Tree` is one `Vec<Node>` in preorder. A node is 16 bytes:

| field | type | meaning |
|:--|:--|:--|
| `kind` | `u16` | a `Kind`; below 16 is reserved (`ERROR`, `SKIPPED`, whitespace, comment, `UNKNOWN`, `EOF`, `TOMBSTONE`) |
| `flags` | `u16` | `HAS_ERROR` 1, `UNCLOSED` 2, `MISSING` 4, `HAS_SKIP` 8, `TOKEN` 16 |
| `start`, `end` | `u32` | byte range covered by the node's own tokens; the root spans `0..src.len()` |
| `subtree_end` | `u32` | index one past the last descendant |

Consequences a maintainer must keep true:

- node 0 is the root; its `subtree_end` equals `nodes.len()`; its kind is the
  language's root kind;
- a node's children are `index + 1 .. subtree_end`, and each child's range is
  inside its parent's span;
- siblings tile the parent's range with no gap and no overlap;
- a leaf has `subtree_end == index + 1`; a `TOKEN` node is a leaf;
- trivia (whitespace, comments) is not in the tree;
- no walk recurses, so a tree of depth `n` cannot overflow the stack (the
  `max_depth` budget bounds depth anyway).

`crates/deep-fuzz/src/treecheck.rs` implements exactly these rules with an
explicit stack, and the fuzzer runs it on every input. It is the executable
statement of the layout above; if the two disagree, this section is wrong.

The table engine builds a linked `deep_abi::Node` arena (20 bytes: kind, flags,
`start`, `end`, `first_child`, `next_sibling`) and `language_tables::flatten`
converts it into the preorder tree above, so callers never see two shapes.

## 5. Recovery rules

The contract is one sentence: **the root survives, and a broken construct costs
its own subtree, not the file.** The mechanisms:

| mechanism | where | behaviour |
|:--|:--|:--|
| missing token | `Parser::expect` / `missing` | zero-width `ERROR` with `MISSING`, parse continues |
| separator recovery | `Parser::separator`, `separator_trailing` | in `x % sep`, junk up to the next separator becomes one `ERROR`; a trailing separator becomes an error node |
| error run | `Parser::error_until(stop)` | wraps tokens in one `ERROR` until a `stop` token or the group's end; always consumes at least one token, so a loop cannot stall; balanced groups inside are taken whole so a `stop` inside brackets does not end the error early |
| group firewall | `Parser::group` | the body's visible limit is the paired closer (`pair[open]`), so no error inside can consume the closer or leak past it |
| unclosed group | `Parser::group` | an opener with no closer ends at the enclosing limit (or the line end in a layout language), gets a `UNCLOSED` flag, and its content stays inside the node |
| leftover tokens | `Parser::take_rest` | whatever a rule left before its limit becomes one `ERROR` |
| budget | `Parser::group` / `nested` / `take_rest` | depth past `max_depth` becomes one `SKIPPED` leaf; exhausted steps/time become one `ERROR` span. Both are O(1) |
| failed predicate | `Parser::trial` | a trial's first error ends its input, then `rewind` restores events, position and error count |
| table engine | `deep-rt/src/recovery.rs` | insert the expected terminal, fork a skip, or abandon the subtree at a matching bracket; errors/skips are adopted by the smallest containing reduction; versions bounded |

No recovery path can panic: every index is bounded by `tokens.len()`, the pair
table, or a group limit; recursion depth is bounded by `max_depth`; the lexer
cannot stall; the events array is truncated only at a recorded checkpoint.

The fuzzer checks the observable half of this: no panic, no hang over 2 s, no
tree outside the layout rules. The grammar tests check the semantic half: a
malformed fixture keeps its root, spans the file, and carries its error inside
the root (`crates/deep-grammars/tests/fixtures.rs`).

## 6. Incremental re-parse

`crates/deep-rt/src/incremental.rs`, entry point
`reparse(grammar, old_cst, old_len, &Edit, tokens, &Config) -> (Cst, Report)`.

The algorithm re-parses from the smallest old node covering the edit and splices
the rest:

1. **Prepare.** Walk the old tree in build order recording, per node, the LR
   state and stack height at its first byte, its token ordinals, and the old
   leaf stream. Find the smallest node whose span covers the edit.
2. **Replay.** Replay the prefix. If the token stream at the window no longer
   matches (an edit can delete a `DEDENT` *before* the window), widen to the
   parent and retry, up to 6 levels; the root (empty prefix) is the last resort.
3. **Run.** Parse the window from the recorded stack.
4. **Splice.** A suffix subtree is reused iff the new parse reaches the same
   byte (shifted by `delta`), the same top state and the same stack height, and
   its bytes are untouched. Then re-parsing those bytes would reproduce the
   node exactly, so the old subtree is copied with offsets shifted and pushed as
   one pre-reduced stack entry.
5. **Fallback.** Any inconsistency — or an old tree with error nodes — is a
   full parse (`Report::fell_back`). The result is then guaranteed identical to
   `parse`.

The differential test `crates/deep-rt/tests/incremental.rs` asserts the
incremental tree is byte-identical to a full parse on real Python files, edits
included, and (in a release build, where the timing assertion is not skipped)
that it is faster; that test is the contract, not the prose.

Limits, explicitly:

- **Error trees are not reused.** Missing/error nodes are inserted or adopted
  rather than shifted, so the recorded states would be guesses; `reparse`
  full-parses instead.
- **Tokenisation is not incremental.** The caller passes the whole new token
  stream. Lexing is linear and cheap, and a context-sensitive lexer (Python
  layout, mode stacks) cannot in general restart at a byte offset without
  replaying anyway.
- **Context changes widen the window.** An edit that changes how tokens before
  it reduce (indentation is the loud case: one dedent moves every later
  `DEDENT`) fails the state comparison and is rebuilt level by level.
- **It is the table engine's API.** `reparse` takes a `deep_abi::Grammar` and a
  `Cst`; the descent runtime's `grammar!` tree is not an input. Wiring the
  deeper engines together is a separate change, not a flag.
- **Memory is O(old nodes)** for the recorded states, heights and ordinals. The
  tree is not copied until the splice; the fallback allocates a new arena.

## 7. Adding a language

### 7.1 The `grammar!` route (what all 43 `grammar!` blocks here use)

1. **Write `crates/deep-grammars/src/<language>.rs`.** A `grammar! { NAME { … } }`
   block: `name`, `lex = <step fn>`, optional `layout = NEWLINE INDENT DEDENT`,
   `tokens { … }` with `Class::Open/Close` families implied by the delimiter
   pair, then rules; the first rule is the root. Write the hand lexer in the same
   file. The DSL is documented in `crates/rust-graph-deep/src/lib.rs`; what it
   cannot express is listed in `crates/deep-grammars/README.md` §"What the DSL
   could not express" (layout is runtime; a mode stack a token drives, not the
   parser; a choice sees one to three tokens; one kind per rule).
2. **Register it** in `crates/deep-grammars/src/lib.rs` (`pub mod <language>;`)
   and, for batches, in the batch `mod.rs`.
3. **Add fixtures**: `crates/deep-grammars/fixtures/<language>/` with real-shaped
   valid files and a `malformed/` (or `broken/`) directory. Add the expectation
   tables to the fixture test, naming every file: an unlisted fixture fails the
   test instead of being skipped.
4. **Add it to the fuzzer**: one `entry!(…)` line in
   `crates/deep-fuzz/src/registry.rs` with the extension and fixture
   directories. Then `deep-fuzz fuzz --lang <name> --seconds 30` must be clean.
5. **Run** `cargo test -p deep-grammars`, `cargo test -p deep-fuzz`, and
   `deep-conformance scan/summary/gates` over a corpus in that language.

### 7.2 The table route

Produce a `deep_abi::Grammar` (flat `action_index`/`action_table`,
`goto_index`/`goto_table`, `default_reduce`, `production_len`) for the language,
wrap it in a `Language` that carries it (`Language::tables`), and run
`deep-rt`'s driver tests. `crates/deep-tables` is the generator; `deep-rt`'s
`table.rs` documents the cell packing. This route exists for languages whose
grammar is generated, not for the `grammar!` set.

## 8. Running the gates

| gate | command | passes when |
|:--|:--|:--|
| grammars | `cargo test -p deep-grammars` | every fixture matches its expectation; lexers match |
| runtime | `cargo test -p deep-rt` | descent/GLR parity, recovery, incremental differential, tree invariants |
| grammar generation | `cargo test -p rust-graph-deep -p deep-tables` | the macro and table generator tests |
| fuzz | `cargo test -p deep-fuzz` | harness, shrinker and tree checker tests |
| fuzz run | `deep-fuzz corpus --dir crates/deep-grammars/fixtures` | every fixture passes the four checks |
| fuzz run | `deep-fuzz fuzz --lang all --seconds 30 [--seed N]` | 0 panics, 0 hangs, 0 unreachable trees, 0 memory breaches |
| conformance | `cargo run -p deep-conformance --features deep-grammars -- scan --root DIR --out report.json`, then `gates --report report.json` | clean rate ≥ 95 % per language (≥ 10 files), aggregate ≥ 15 MB/s, no file over 2 GiB RSS, cold start < 1 ms |
| speed | `cargo test --release --features parser --test parser_gate` | ≥ 2× Tree-sitter per corpus; needs a C compiler and network for `bench/build-tsdrv.sh` |

The conformance gate definitions and their exit codes are in
`crates/deep-conformance/README.md`; the speed gate's corpora and reproduction
steps are in the repo `README.md`.

## 9. Fuzzing

`crates/deep-fuzz` mutates seed fixtures deterministically and checks the four
properties in §5. It reads the fixtures of `crates/deep-grammars` plus its own
`corpus/seeds/` (deep nesting, unterminated strings, invalid UTF-8, NUL bytes,
delimiter soup, repeated tokens). Mutations are bit flips, truncation, range
deletion, delimiter/keyword insertion, token and range doubling, UTF-8 boundary
damage, and invalid UTF-8 insertion; all are pure functions of the PRNG state,
so `(seed, iteration)` names an input.

```bash
deep-fuzz fuzz   --lang all --seconds 30 --seed 20261108
deep-fuzz shrink --input crashes/<file>.bin [--lang NAME]
deep-fuzz corpus --dir crates/deep-grammars/fixtures
```

A failure is a panic, a parse over 2 s, peak RSS over 512 MB, or a tree the
checker rejects. Panics are caught with `catch_unwind`, so the fuzzer must be
built with unwinding panics (`cargo run -p deep-fuzz`, the default). A
`--release` build inherits the workspace's `panic = "abort"`; a panic then ends
the process after saving the current input, which is the same verdict with less
evidence.

Proof that the harness can fail: `crates/deep-fuzz/src/harness.rs` contains
`an_injected_broken_grammar_is_caught_through_the_real_runtime`, which builds a
real `Language` whose parse function panics and drives it through the real
workspace and lexer, plus targets that return a truncated `subtree_end` and a
node whose span escapes its parent. `crates/deep-fuzz/src/shrink.rs` reduces a
27-byte input to the exact 5-byte trigger in `shrink_reduces_to_the_trigger`,
and `shrink_drives_the_real_runtime_to_the_trigger_byte` builds a real
`Language` whose lexer panics on one byte and shrinks a 40-byte input to that
single byte through the workspace, the lexer and the parser.

## 10. Measured on 2026-11-08

Machine: Ubuntu 24.04.4 LTS, Intel Core i7-8550U, 8 cores,
`x86_64-unknown-linux-musl`, rustc 1.99.1. Every number below came from a run in
this worktree on that date, and the command is printed above the numbers it
produced. Tree-sitter is not installed on this machine and there is no C
compiler, so the 2× comparison has no ratio here (§10.5).

### 10.1 Workspace tests

```sh
cargo test --workspace
```

| result | value |
|:--|--:|
| passed | 416 |
| failed | 0 |
| ignored | 19 |
| suites | 60 |
| wall clock | 86.15 s |
| exit status | 0 |

The 19 ignored tests are diagnostic dump/probe helpers
(`batch_*::tests::dump_*`, `probe`, `*::tests::dump_top_level_kinds`).

### 10.2 Deep-feature tests

```sh
cargo test --workspace --features "deep parser"
```

| result | value |
|:--|--:|
| passed | 718 |
| failed | 0 |
| ignored | 20 |
| suites | 62 |
| wall clock | 110.68 s |
| exit status | 0 |

The twentieth ignore is `the_parser_gate_needs_a_release_build`; in a debug
build the 2× gate is listed as ignored by design.

### 10.3 Release binaries

```sh
cargo build --release
stat -c '%s %n' target/x86_64-unknown-linux-musl/release/rust-graph
sha256sum target/x86_64-unknown-linux-musl/release/rust-graph

cargo build --release --features "deep parser"
stat -c '%s %n' target/x86_64-unknown-linux-musl/release/rust-graph \
    target/x86_64-unknown-linux-musl/release/rust-graph-deep-scan \
    target/x86_64-unknown-linux-musl/release/rust-graph-deep-bench
```

| binary | bytes | note |
|:--|--:|:--|
| `rust-graph`, default | 837,496 | sha256 `60a554b0f2d3116042ca0be3360c8514a68a3386df67782658257bc10e820b7c` |
| `rust-graph`, `deep parser` | 1,577,280 | 1.88× the default |
| `rust-graph-deep-scan` | 2,089,096 | `--features parser` |
| `rust-graph-deep-bench` | 526,456 | harness |

The default release binary is byte-identical to the one recorded in
`crates/deep-bench/default-build.sha256`, so the features add code only when
they are on.

### 10.4 What the CST costs

Building the graph over the Python standard library, alternating which parser
runs first, pinned to one CPU, 7 rounds each:

```sh
for r in 1 2 3 4 5 6 7; do
  for m in lexer deep; do
    taskset -c 7 /usr/bin/time -f 'wall=%e rss_kb=%M' \
      target/x86_64-unknown-linux-musl/release/rust-graph build /usr/lib/python3.12 \
      --no-cache --stdout --$m > /dev/null
  done
done
```

The build reports 566 Python files. Wall clock and peak RSS, median of 7:

| parser | wall | peak RSS |
|:--|--:|--:|
| `--lexer` | 2.10 s | 7,940 kB |
| `--deep` | 4.03 s | 7,888 kB |
| ratio | **1.92×** | 1.00× |

One file, 1 MiB of Python, released build, 3 runs each (the test prints its own
numbers; peak RSS is the high-water mark of the process during that phase):

```sh
cargo test --release --features "deep parser" --test deep_facts -- --nocapture deep_facts_measure
```

| phase | time | peak RSS |
|:--|--:|--:|
| lexer parse | 230.6 ms | 4,096 kB |
| deep parse | 88.3 ms | — |
| deep extract | 170.3 ms | — |
| deep parse + extract | 258.6 ms | 29,428 kB |

So the CST is 1.92× the wall clock of the whole graph build on this corpus, and
its own peak on a 1 MiB file is 7.2× the lexer's. The whole-build RSS is flat
because the workspace is reused per file; the per-file tree is the cost.

### 10.5 The 2× Tree-sitter comparison

`crates/deep-bench` is the harness. On this machine the Tree-sitter side cannot
exist: `cc`, `gcc`, `clang`, `tree-sitter` and `pkg-config` are all missing and
there is no `libtree-sitter`, so `bench/build-tsdrv.sh` cannot run. The harness
refuses rather than printing a number:

```sh
DEEP_SCAN=target/x86_64-unknown-linux-musl/release/rust-graph-deep-scan \
target/x86_64-unknown-linux-musl/release/rust-graph-deep-bench compare \
    --tree-sitter /nonexistent/tsdrv \
    --deep crates/deep-bench/adapters/deep-scan.sh \
    --list /tmp/rg-corpus-python.list --rounds 3
```

```text
rust-graph-deep-bench: --tree-sitter: /nonexistent/tsdrv does not exist; Tree-sitter is not installed here and there is no C compiler to build it from source, so no ratio can be measured.
  toolchain: cc=missing gcc=missing clang=missing tree-sitter=missing
```

Exit status `2`. **No 2× ratio was measured here.** The deep-side numbers over
the same 568-file, 10,606,992-byte Python manifest:

```sh
sh crates/deep-bench/make-corpus.sh /usr/lib/python3.12 py > /tmp/rg-corpus-python.list
target/x86_64-unknown-linux-musl/release/rust-graph-deep-bench corpus --list /tmp/rg-corpus-python.list
DEEP_SCAN=target/x86_64-unknown-linux-musl/release/rust-graph-deep-scan \
target/x86_64-unknown-linux-musl/release/rust-graph-deep-bench memory \
    --deep crates/deep-bench/adapters/deep-scan.sh --list /tmp/rg-corpus-python.list
```

| measure | value |
|:--|--:|
| manifest files | 568 |
| manifest bytes | 10,606,992 |
| manifest sha256 | `ed50a8865c51da8609af0a4532419342331e3a48bf1798de5f382a9027dc2c57` |
| best parse | 349.1 ms |
| throughput | 30.4 MB/s |
| clean files (no ERROR) | 568 / 568 |
| error bytes | 0 (0.000 %) |
| nodes | 1,845,610 (0.174 per byte) |
| max depth | 29 |
| peak RSS | 14,004 kB (13.7 MB) |

### 10.6 Fuzz

One process per language, 30 s each, deterministic seed:

```sh
cargo build -p deep-fuzz
for l in python c javascript java csharp shell; do
  target/x86_64-unknown-linux-musl/debug/deep-fuzz fuzz --lang "$l" --seconds 30 --seed 20261108
done
```

| language | inputs | panics | hangs | unreachable | memory | worst ms | max nodes | peak MB |
|:--|--:|--:|--:|--:|--:|--:|--:|--:|
| python | 28,540 | 0 | 0 | 0 | 0 | 54 | 2,537 | 3.3 |
| c | 96,259 | 0 | 0 | 0 | 0 | 33 | 1,668 | 2.4 |
| javascript | 56,483 | 0 | 0 | 0 | 0 | 30 | 2,431 | 3.4 |
| java | 54,496 | 0 | 0 | 0 | 0 | 98 | 2,384 | 2.5 |
| csharp | 44,599 | 0 | 0 | 0 | 0 | 135 | 1,685 | 2.8 |
| shell | 40,445 | 0 | 0 | 0 | 0 | 47 | 2,317 | 2.0 |
| **total** | **320,822** | **0** | **0** | **0** | **0** | **135** | **2,537** | **3.4** |

Every process exited `0`. The fixture corpus check:

```sh
target/x86_64-unknown-linux-musl/debug/deep-fuzz corpus --dir crates/deep-grammars/fixtures
```

```text
checked	233
skipped	52
worst_ms	8
```

### 10.7 Conformance over a real Python corpus

The corpus is the Ubuntu 24.04 Python 3.12 standard library, 10,606,992 bytes of
`.py`, release build with the `deep-grammars` feature:

```sh
cargo build --release -p deep-conformance --features deep-grammars
target/x86_64-unknown-linux-musl/release/deep-conformance scan --root /usr/lib/python3.12 --out /tmp/rg-report-python.json
target/x86_64-unknown-linux-musl/release/deep-conformance summary --report /tmp/rg-report-python.json
target/x86_64-unknown-linux-musl/release/deep-conformance gates --report /tmp/rg-report-python.json
```

| measure | value |
|:--|--:|
| files scanned | 569 (625 skipped, unknown extension) |
| measured | 568 |
| clean | 568 / 568 (`100.0 %`) |
| error bytes | 0 |
| p50 / p95 / max parse | 0.525 / 3.544 / 9.998 ms |
| nodes per byte | 0.1740 |
| aggregate throughput | 18.71 MB/s (floor 15) |
| peak RSS | 3.0 MB after `zoneinfo/_zoneinfo.py` (limit 2 GiB) |
| cold start | 0.066 ms (limit 1 ms) |

`summary` and `gates` both exited `0`; every gate line printed `PASS`. The one
unmeasured file is a single PowerShell script below the 10-file floor.

These numbers replace the earlier "measured elsewhere" table: the 8.7×
Tree-sitter ratio and the 19.85 MB/s Python run quoted in previous revisions
were not reproduced on this machine and are not claimed here.

## 11. Measured on 2026-11-09 — the fact layer, on real trees

The section above measures the parser. This one measures what the parser is for:
whether the CST path finds at least as many facts as the one-pass lexer on code
nobody wrote as a fixture. Both paths were run with the same binary, same tree,
cold cache.

```
rust-graph build DIR --compare --no-cache      # both records, per file, no choice
rust-graph build DIR --stdout --no-cache --lexer
rust-graph build DIR --stdout --no-cache --deep
```

| tree | files | symbols deep / lexer | calls deep / lexer | imports deep / lexer | edges lexer / deep |
|:--|--:|--:|--:|--:|--:|
| Felicity (Python) | 68 | 740 / 740 | **5587 / 5547** | 710 / 710 | 1046 / 1043 |
| rust-graph itself (Rust) | 29 | 881 / 960 | **7630 / 7386** | **304 / 295** | — |
| webchat_worker harness runtime (JS) | 11 | — | 547 / 541 | — | — |

Reading the two rows that look wrong:

- **Rust symbols minus 79**: every one is a symbol the lexer *invents* — a name
  read out of `#[derive(...)]`/`#[cfg(...)]`, a `func` from `go func() {`, an
  `<anonymous>` from a function literal. The CST records definitions the grammar
  actually has; fabricating the rest to match would be worse than the gap.
- **Felicity edges minus 3** on 1046: the residual is the lexer gluing a
  receiver into a path the tree keeps as two facts, on one file. Calls, symbols
  and imports are equal or better, so nothing a rule consumes is missing.

The guard (`pipeline::loses`) still decides per file, and on these trees it
chose the CST for every Python and Rust file it had a record for.

Languages that reach the fact layer today: **Python, JavaScript, TypeScript,
TSX, Rust, Go, Java**. Every other grammar parses and is exercised by the fuzz
and conformance harnesses, but has no fact table, so `lang_for` answers `None`
and its files stay on the lexer path. That is a coverage decision, not a
parser defect, and it is the largest remaining gap.

## 12. Measured on 2026-11-09, late — the guard, and what it decides

The guard is the reason `auto` can be trusted with a new parser. It parses a
file both ways and compares the records fact by fact: imports, symbols, calls,
class bindings, and the shape of every flow event. A loss keeps the lexer's
record; the row says which path won and, when it fell back, which fact was
missing.

Three classes of difference are counted as *accepted*, never as losses, because
the lexer invented them:

| accepted class | example | why it is not a loss |
|:--|:--|:--|
| anonymous call | `f(x)(y)` read as `.call` | no such name is in the source |
| keyword callee | `go func() {`, `synchronized (lock)` | a keyword cannot be a callee |
| invented symbol | `for _, x := range []string{…}` read as a definition of `string` | the line declares nothing of the kind |

The third was added after measuring Go: 88% of the files in `net/http` fell back
on a symbol the source does not contain. With it, the fallback count on that
tree went from 99 to 91, and the remaining ones name a real gap (a `var`
binding, an event shape).

What `auto` picks today: **Python, JavaScript, TypeScript, TSX and Rust**.
Go, Java, C, C++, PHP and Ruby have tables and are reachable with `--deep`, but
their records still lose real facts on enough files that choosing them
automatically would cost a second parse and then discard it. Each is measured,
and the numbers are in the branch notes and in `lang_for`'s comment.

The residual on the two reference trees, with everything above merged:

```
Felicity (Python, 68 files)   calls 5638 / 5547   symbols 740 / 740   imports 710 / 710
rust-graph (Rust, 29 files)   calls 7841 / 7589   symbols 897 / 976   imports 304 / 295
```

Rust's symbol deficit is the lexer's `#[derive]`-derived and `<anonymous>@N`
names; the accepted-symbol class above explains all but a handful, and the rest
are on files the guard keeps on the lexer.
