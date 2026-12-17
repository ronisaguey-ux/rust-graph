# rust-graph

A code knowledge graph for **43 languages** in one static binary. No parser
libraries, no crates: Rust standard library only.

It walks a source tree, lexes each file once, and writes a single JSON document
with what it found — symbols, calls, imports and per-function value flow. It
reports facts and does not judge them. It has no idea what a source, a sink or a
vulnerability is; a reader decides that from the facts.

- **Zero dependencies.** `cargo build` needs nothing but a Rust toolchain. There
  is no `tree-sitter`, no `serde`, no `regex`; the SHA-256, the JSON writer and
  the lexer are in this repository.
- **Deterministic.** The same tree produces the same bytes, on any machine.
- **Bounded.** Facts spool to disk while the walk runs and the JSON is streamed
  out, so peak memory does not scale with the size of the graph.
- **Honest edges.** Every edge says whether the source states it (`EXTRACTED`) or
  a heuristic chose it (`INFERRED`, with the strategy named). Ambiguity is
  reported as `unresolved` rather than guessed.

## Why it exists

Most code-graph tools assume a C toolchain and a parser library per language, an
embedding database, or a hosted service. That is a fine trade for a workstation
and a poor one for a build box that must stay small, offline and reproducible.
rust-graph is the opposite bet: one binary you can `scp` anywhere, that reads a
tree in a fraction of a second and writes a file you can grep, diff and archive.

It is the graph engine behind a private static analyser, but nothing here is
specific to that use. If you have a tree of source and want to know what calls
what without installing anything, this is built for you.

## Quick start

```bash
git clone https://github.com/ronisaguey-ux/rust-graph
cd rust-graph

cargo build --release
./target/release/rust-graph build path/to/repo
```

Three files land in `path/to/repo/.rust-graph/`:

| File | What it is |
|:--|:--|
| `graph.json` | the graph, schema below |
| `report.md` | a short human summary: counts, languages, how calls resolved |
| `facts.pack` | the per-file fact cache, opaque and safe to delete |

For a fully static binary (no libc, runs on any Linux of the same architecture):

```bash
cargo build --release --target x86_64-unknown-linux-musl
```

Write somewhere else, or to stdout:

```bash
rust-graph build path/to/repo --out /tmp/graphs
rust-graph build path/to/repo --stdout | jq '.edges | length'
```

## Command line

```
rust-graph build <root> [--out DIR] [--stdout] [--cache DIR] [--no-cache]
                        [--max-files N] [--max-file-bytes N]
rust-graph languages
rust-graph --version
```

| Flag | Meaning |
|:--|:--|
| `--out DIR` | Write `graph.json` here instead of `<root>/.rust-graph`. |
| `--stdout` | Stream the graph to standard output; nothing is written. |
| `--cache DIR` | Keep the per-file fact cache here instead of `<root>/.rust-graph/cache`. |
| `--no-cache` | Parse everything; write no cache. |
| `--max-files N` | Stop walking after N files and set `truncated: true`. |
| `--max-file-bytes N` | Skip files larger than N bytes and count them in `too_large`. |

`languages` prints one line per extension: `extension`, `tag`, `name`. It is the
authoritative list and always matches the lexer.

Exit status is `0` on success and `2` on a usage error, an unreadable root or an
output path that cannot be written. A tree with no files is a success with an
empty graph — that is a fact about the tree, not a failure.

## Output

```json
{
  "version": 1, "tool": "rust-graph", "files": 2, "bytes": 126,
  "truncated": false, "too_large": 0,
  "sources":    [{"path": "app/a.py", "lang": "PY", "sha256": "…", "bytes": 83, "lines": 7}],
  "symbols":    [{"id": "app/a.py:main", "name": "main", "owner": "", "file": "app/a.py",
                  "line": 5, "end_line": 7, "kind": "function", "lang": "PY", "params": ["x"]}],
  "edges":      [{"caller": "app/a.py:main", "callee": "app/b.py:run", "line": 7,
                  "kind": "call", "tag": "EXTRACTED", "strategy": "import"}],
  "imports":    [{"file": "app/a.py", "line": 2, "module": "app.b", "name": "run", "alias": "run",
                  "star": false, "target": "app/b.py", "tag": "EXTRACTED"}],
  "unresolved": [],
  "flows":      [{"symbol": "app/a.py:main", "events": [], "calls": []}]
}
```

Paths are relative to the root and use `/` on every platform, so two graphs of
the same tree compare equal regardless of where it was checked out. Symbol ids
are `<path>:<qualified name>`, where the qualified name includes the owner for
methods (`app/views.py:B.get`).

`truncated` is true when `--max-files` stopped the walk, and `too_large` counts
files skipped by `--max-file-bytes`. **Check both before trusting a graph as
whole** — a truncated graph is a partial answer, not a clean one.

### What an edge means

| Field | Values |
|:--|:--|
| `kind` | `call`, `inherit`, `include` |
| `tag` | `EXTRACTED` — an import or a definition in the same file states it; `INFERRED` — a heuristic chose the target |
| `strategy` | the heuristic that ran: `import`, `same-file`, `same-directory`, `qualified`, `unique-name`, `export-map` |
| `line` | where the call appears, 1-based |

A call name with more than one plausible target goes to `unresolved` with the
candidates, never to `edges`. A graph that resolves nothing is not wrong; it is
telling you the tree did not give it enough to decide.

### Value flow

`flows` holds, per function, the local events (`assign`, `param`, `return`,
`call`) and the calls it makes, in source order. This is what lets a reader ask
"does this parameter reach that call" without a type system. It is a record of
what the function does with its values, not a dataflow solution: no aliasing
beyond direct assignment, no points-to analysis, no interprocedural fixpoint.

## Languages

43 languages, 89 extensions. `.m` is resolved by content — Objective-C and
MATLAB look alike at a glance and do not at the first line.

The table is the whole language set in one place: the extensions a file is
recognised by, how many files of that language fell back to the lexer in the
last full sweep, what they cost in loss rows, and whether the CST reader already
carries a fact table for it (`--deep`). Every language has its own reader module under
`src/deep_facts/` (one file per language; C, C++ and Objective-C share
`c_family.rs`, JavaScript and TypeScript share `javascript.rs`, Visual Basic and
VB.NET share `vbnet.rs`), so `--deep` produces facts for all of them, not just a
parse. The grammars live in `crates/deep-grammars` and some still degrade on real
code; the loss-row column is where that shows.
`—` in the loss-row column means that language was under the file gate when the
sweep ran and its rows were not counted separately.

| Language | Extensions | Files with fallback | Loss rows | Deep facts |
|:--|:--|--:|--:|:--|
| C | `.c` `.h` | 0 | 0 |  |
| C++ | `.cc` `.cpp` `.cxx` `.hh` `.hpp` `.hxx` `.ipp` | 111 | 2 |  |
| C# | `.cs` | 764 | 214 |  |
| Clojure | `.clj` `.cljc` `.cljs` | 106 | — |  |
| COBOL | `.cbl` `.cob` `.cpy` | 70 | — |  |
| Crystal | `.cr` | 1,496 | 69 |  |
| D | `.d` | 412 | 159 |  |
| Dart | `.dart` | 3,816 | 499 |  |
| Elixir | `.ex` `.exs` | 479 | 3,507 |  |
| Elm | `.elm` | 0 | — |  |
| Erlang | `.erl` `.hrl` | 381 | 118 |  |
| F# | `.fs` `.fsx` | 114 | — |  |
| Fortran | `.f` `.f03` `.f08` `.f90` `.f95` `.for` | 236 | 2,186 |  |
| Go | `.go` | 74 | 43 | `--deep` |
| Groovy | `.gradle` `.groovy` | 80 | — |  |
| Haskell | `.hs` `.lhs` | 155 | 4 |  |
| Java | `.java` | 50 | 33 | `--deep` |
| JavaScript | `.js` `.jsx` `.mjs` `.cjs` | 0 | 0 | `--deep` |
| Julia | `.jl` | 7 | — |  |
| Kotlin | `.kt` `.kts` | 601 | 108 |  |
| Lua | `.lua` | 10 | 8 |  |
| MATLAB | `.m` (by content) | 0 | — |  |
| Nim | `.nim` | 290 | 71 |  |
| Objective-C | `.mm` `.m` (by content) | 16 | 0 |  |
| OCaml | `.ml` `.mli` | 20 | — |  |
| Pascal | `.pas` `.pp` `.dpr` | 2,715 | 824 |  |
| Perl | `.pl` `.pm` | 9 | — |  |
| PHP | `.php` `.phtml` | 675 | 1,330 |  |
| PowerShell | `.ps1` `.psm1` | 23 | 1 |  |
| Python | `.py` `.pyi` | 16 | 8 | `--deep` |
| R | `.r` `.rmd` | 826 | 6,625 |  |
| Ruby | `.rb` `.rake` `.gemspec` | 948 | 2,034 |  |
| Rust | `.rs` | 26 | — | `--deep` |
| Scala | `.sc` `.scala` | 82 | — |  |
| Shell | `.sh` `.bash` `.zsh` `.ksh` | 436 | 468 |  |
| Solidity | `.sol` | 139 | 184 |  |
| SQL | `.sql` `.ddl` | 209 | 6 |  |
| Swift | `.swift` | 68 | — |  |
| Tcl | `.tcl` | 522 | 3 |  |
| TypeScript | `.ts` `.tsx` `.mts` `.cts` | 28 | — | `--deep` |
| Visual Basic | `.vb` `.bas` `.cls` `.vbs` | 73 | 0 |  |
| Zig | `.zig` | 3,622 | 1,828 |  |
| AWK | `.awk` | 284 | 883 |  |

Adding a language means adding rows to one table (`src/langs.rs`) — extension,
tag, keyword sets, comment style, definition patterns. There is no grammar to
generate and no build step.

## Where the work stands

Two readers exist and are held to each other by a guard: a one-pass lexer that
reads every language, and a CST parser behind `--deep` that currently extracts a
fact table for **five languages** — Python, JavaScript/TypeScript (one shared
reader), Rust, Go and Java. Only Python, JavaScript, TypeScript and Rust
are chosen by `auto`; Go and Java have tables but their records still lose to the
lexer often enough that the guard keeps the lexer, so paying for a second parse
would be wasted (`src/deep_facts/mod.rs:786`).

The other 37 languages parse in `crates/deep-grammars` and pass the guard, but
have no fact-extraction table, so their files stay on the lexer path. That is the
largest remaining gap, and it is a coverage decision, not a parser defect. The
`--deep` column in the language table is the exact list: six rows, five readers.

### The gates

A language is not done because its file percentage looks small: the corpus median
file is 94 lines, so a fallback on a 40-line file and a fallback on an 1,800-line
file count the same in a file percentage and nothing like the same to a reader.
These are the official acceptance gates (`docs/TARGETS.md`):

| gate | value | why |
|:--|--:|:--|
| **LOC-weighted fallback per language** | **≤ 2%** | the real measure of how much code a CST reader cannot record |
| file-weighted fallback per language | ≤ 5% | a floor, not the goal — it flatters an empty file |
| corpus-wide LOC lost | ≤ 0.5% | stops a few huge languages hiding behind the small ones |
| largest single FRCE class | ≤ 20% of remaining losses | keeps the work targeted instead of sprawling |
| FRCE unclassified | < 3% | a fallback whose reason nobody can name is not a lead |

Every attempt reports both weightings, on both corpora (normal and 700+ LOC),
before and after. A change that improves one weighting and worsens the other is a
revert.

### Last measured

Four corpora, 2026-11-17, release binary, `tools/phase4_gate.py`:

| corpus | files | files with a fallback |
|:--|--:|--:|
| JavaScript | 1,854 | 0 |
| TypeScript | 2,000 | 2 |
| Python | 568 | 0 |
| Rust | 1,816 | 3 |

The per-language numbers in the table above come from a full sweep of corpus45 on 2026-12-16 with one fast-release (non-LTO) binary built from main 7f96df9a, RG_LOSSES=1 RG_AUDIT=1 per language directory; runtimes are upper bounds and the C# row is pending (its audit died twice on a full box disk). Rows carried over from the 2026-11-24 sweep are the languages without a corpus45 directory. The raw table is docs/corpus45-table.md
The gates decide whether a language is done, not the raw count: files only fall
when a file loses its *last* loss, so the row count is the honest progress bar,
and a change that raises rows is a regression even when files fall.

## Plan

The checklist this repository is being executed against, in order. Later phases
do not start early; each one is gated by the numbers of the phase before it.

- [x] **Phase 0 — two readers, one guard.** A one-pass lexer and a CST parser
      produce the same facts, and `pipeline::loses` names the fact whenever the
      CST misses one. A file is only read by the CST when it covers every lexer
      fact; otherwise the lexer's record is kept and the loss is counted.
- [x] **Phase 1 — the first five fact tables.** Python, JavaScript/TypeScript,
      Rust, Go and Java have CST readers that emit symbols, calls, imports and
      flow events. Four of them are wired into `auto`.
- [ ] **Phase 2 — per-language targets for all 43.** Every language measured on
      its 1,000+ file corpus against the gates above, with a baseline recorded per
      language, so "progress" is a comparison against a number and not an
      impression. The 2026-11-24 sweep is the current baseline.
- [ ] **Phase 3 — a fact table for the remaining 37 languages**, in tiers so each
      landing is measurable:
      - tier 1 (web, cloud, enterprise SAST): PHP, C#, Ruby, Kotlin, Swift, Dart,
        C, C++;
      - tier 2 (scripting, ops, smart contracts): Shell, PowerShell, Solidity,
        Lua, Perl, Elixir, Scala, Groovy;
      - tier 3 (systems, legacy, scientific): Erlang, Haskell, OCaml, F#, Clojure,
        Zig, Nim, D, Pascal, COBOL, Fortran, R, Julia, SQL, AWK, Tcl, Objective-C,
        Visual Basic, Elm, Crystal, Assembly, MATLAB.
      A new table exposes `CST_MISSING_KIND` and `PAIR_AMBIGUOUS` mismatches an
      empty table never hit, so each tier is measured before the next begins.
- [ ] **Phase 4 — every language under the gates.** LOC-weighted ≤ 2% and
      file-weighted ≤ 5% per language, ≤ 0.5% corpus-wide LOC lost, FRCE classes
      ranked and attacked largest-first, unclassified under 3%.
- [ ] **Phase 5 — the parser gate across languages.** `tests/parser_gate.rs`
      currently enforces a 2x speed-up over Tree-sitter and zero clean-file
      regressions on pinned Python corpora. Extend the pinned 200-file slices to
      TypeScript, Rust, Go, Java, C#, PHP, Ruby and C++, so every release is
      checked on every wired language.
- [ ] **Phase 6 — the blind sample.** Once all 43 languages pass on the tuning
      corpora, stop trusting them: draw a sealed blind sample by repository (a
      slice that was never tuned against, drawn from repositories the corpus has
      not seen), run it once, and record the number. If it fails any gate, fix
      against the failures it exposes — and a sample that has now been looked at
      is training data, not a blind one, so discard it and draw a **new** blind
      sample. Repeat, fix-then-fresh-sample, until a blind sample drawn and
      measured cold passes the gates on every language. A language whose corpus
      cannot be split is measured cold from freshly fetched repositories and makes
      no split-holdout claim.

**What is running now.** Phase 2 and 3: the four `auto` languages are held at
their numbers above, and the next tables are the tier-1 languages (PHP, C#, Ruby,
Kotlin, Swift, Dart, C, C++) measured on the `corpus45` corpora. The rule the
campaign runs on: measure before and after every change, track loss rows as well
as files, revert any change that raises rows, and state the resume point when a
run ends mid-language.

**End goal.** A full tree-sitter equivalent — or better — rewritten in Rust:
every grammar hand-written, no C, no crates, all 43 languages on one CST reader
with fact tables on top. Everything above is the path there, not a detour from
it.

## How it works

```
walk  →  lex  →  parse  →  facts  →  resolve  →  stream JSON
```

1. **Walk.** Deterministic order, symlinks not followed, binary and oversized
   files skipped and counted. File content is hashed as it is read.
2. **Lex.** One pass per file with a per-language table: strings, comments,
   numbers, identifiers. No syntax tree is built.
3. **Parse.** Block and scope tracking finds definitions (function, method,
   class, struct, interface, trait, module, macro) and the calls inside them.
4. **Facts.** Each file's symbols, imports, calls and flows are written to the
   cache keyed by its SHA-256, so an unchanged file is never lexed twice.
5. **Resolve.** Imports first (exact, then module-relative, then package root),
   then same-file, then same-directory, then a unique name across the tree.
   Anything ambiguous is left unresolved.
6. **Stream.** Sources, symbols, edges, imports and flows are written in chunks.
   The graph is never materialised whole in memory.

## Caching

Facts are cached in one binary pack, `<root>/.rust-graph/facts.pack`: a magic
header, the fact-format version, then one row per path with its SHA-256 and its
facts. A rebuild re-hashes every file, reuses the rows whose hash is unchanged,
and parses only the rest, then re-resolves the whole tree — resolution is cheap,
parsing is not.

The pack is versioned: a pack from another fact format is ignored rather than
trusted, so an upgrade re-parses instead of producing a half-old graph. A torn or
unreadable pack is treated the same way. `--no-cache` bypasses all of it and
writes none.

Two consequences worth knowing: rebuilding after touching one file is fast, and
`git status` in the analysed repository will show `.rust-graph/` as untracked
unless you add it to `.gitignore`.

## Performance

Numbers from this repository's benchmark, on one core of the development
machine. The trees are synthetic Python, JavaScript and C files generated by
`tests/benchmark.rs`, about 2.4 KB each. Real code varies. Reproduce with:

```bash
cargo test --release --target x86_64-unknown-linux-musl --test benchmark -- --nocapture --test-threads=1
```

| Measure | Target | Measured |
|:--|--:|--:|
| Static binary size | under 2 MB | 1,244,104 bytes |
| Cold start | under 50 ms | 0.41 ms |
| 1,000 files, median | under 300 ms | 708 ms (misses the limit since the deep reader covered every language - a real regression, tracked) |
| 10,000 files, peak RSS | under 64 MB | 10.6 MB |
| 10,000 files, time | none set | 5.2 s |

The 10,000-file graph is 72 MB of JSON. Peak RSS stays low because facts spool to
disk while the walk runs and the JSON is streamed out, so the graph is never held
in memory whole. A reader that loads that JSON pays for it again, and a JSON
parser in a scripting language can need several times the file size.

This table compares rust-graph with nothing. The one comparison with another
tool is the parser gate below.

### The fact layer

A tree on its own is not a result. `--deep` exists to produce the same facts the
one-pass lexer produces — symbols, calls, imports, flow events — with more
information about each. `src/deep_facts/` holds one table per language, and
`lang_for` is the list of languages a file may take the CST path for:

| language | tags | what the CST adds |
|:--|:--|:--|
| Python | `PY` | f-string fields, annotated assignments, assigned lambdas, multi-target patterns |
| JavaScript, TypeScript, TSX | `JS`, `TS` | template substitutions, tagged templates |
| Rust | `RS` | `impl` owners, `use` paths, struct-literal values |
| Go | `GO` | receiver-named methods, interface signatures |
| Java | `JAVA` | heritage clauses, typed parameters |

Every other grammar in `crates/deep-grammars` parses and is exercised by the
fuzz and conformance harnesses, but has no fact table yet, so its files stay on
the lexer path.

**The guard.** `pipeline::loses` parses a file both ways and compares the
records fact by fact — imports, symbols, calls, class bindings, and the shape of
every flow event (targets, and the names, calls and constants in each value).
Any loss keeps the lexer's record and is counted as a fallback; the JSON says
which path won per file (`path_choice`) and the counts (`paths`). `--compare`
prints both sides without choosing, which is how the numbers above were
measured.

### Reproducing the parser gate

The deep scan (`--features parser`, the `rust-graph-deep-scan` binary) has a
real parser per language. Each language ships only if it parses real code at
least **2× faster than Tree-sitter** on the corpora in `bench/corpus`. The gate
is a test, `tests/parser_gate.rs`, and it fails when any corpus drops below 2×
or below the clean-file count its list states. To run it:

```bash
sh bench/build-tsdrv.sh      # once: fetches pinned Tree-sitter sources, builds target/bench/tsdrv
cargo test --release --features parser --test parser_gate -- --nocapture
```

The first command needs git, a C compiler and the network. It fetches
Tree-sitter v0.27.2 and each grammar at the commit pinned in the script, and
builds `bench/tsdrv.c` against them at `-O3`. The test then takes about
40 seconds for Python. Each list in `bench/corpus` names its files by absolute
path with their size and SHA-256. The test checks every file before timing and
fails if one is missing or changed. The Python lists name files that Ubuntu
26.04 installs. Elsewhere, put a copy of those files under a directory and set
`RG_CORPUS_ROOT=DIR`.

Each round runs both parsers on the whole corpus. Every file is parsed 5 times
and the fastest time counts. The two parsers alternate going first. The test
takes the median of 7 rounds and pins both to one CPU with `taskset` when it is
installed. `RG_GATE_CPU=N` chooses the CPU, `RG_GATE_ROUNDS=N` sets the number
of rounds, and `RG_GATE_ONLY=python-a` runs only the lists you name. You should
see one summary line per corpus, ending in `ok`. These are the 2026-11-08
numbers on the development machine (8 cores, pinned to CPU 7):

| Corpus | Files | Bytes | Deep scan | Tree-sitter | Speed-up | Clean files (deep / Tree-sitter) |
|:--|--:|--:|--:|--:|--:|--:|
| python-a (CPython 3.14 stdlib) | 200 | 3,423,925 | 36.7 ms | 318.0 ms | 8.7× | 200 / 200 |
| python-b (Ubuntu dist-packages) | 400 | 5,528,880 | 71.2 ms | 611.1 ms | 8.6× | 400 / 400 |

The ratio matters, not the milliseconds. On another machine, expect different
times and a similar ratio.

## What the record holds

The document is a description of the tree, and everything in it is either read
from the source or labelled as a guess:

- **Symbols, calls, imports, flows.** Each function's parameters, the calls in
  its body, the imports that resolve them, and the events that move values
  between them.
- **Every edge is labelled.** `EXTRACTED` when the source states it, `INFERRED`
  with the strategy name when a heuristic chose it, and `unresolved` when the
  name matched nothing — so a missing edge is visible, never a silent zero.
- **Two readers, one choice.** A one-pass lexer and a CST parser run on the same
  file; auto uses the CST record only when it covers every fact the lexer found,
  and otherwise keeps the lexer's record and names the fact it would have lost.
- **Value flow is per language.** The languages in the table above carry `flows`
  with one event per binding, call and return; the rest carry symbols, calls and
  imports, and the file says which reader produced them.
- **Nothing is judged.** No severity, no rule id, no CVE and no policy lives in
  this output: the record says what the code contains, and the caller decides
  what that means.

Bounds that are properties of the design, not of a particular tree:

- The same tree produces the same bytes on any machine; the output carries no
  timestamp, no absolute path and no hash-map iteration order.
- Peak memory is bounded by the streaming chunk, not by the size of the graph.
- Symbolic links are not followed; named pipes and devices are skipped.

## Allocator

`src/alloc.rs` is a small size-class allocator. A parse makes millions of
short-lived small strings, and musl's `malloc` is slow at that: replacing it took
1,000 files from 343 ms to 216 ms on the static build. It is the only `unsafe`
code path of any size, and it has its own unit tests.

## Design rules

1. **No crates, ever.** A dependency is a supply-chain surface and a build
   requirement. Everything needed is in this repository.
2. **Deterministic output.** Same tree, same bytes — no hash-map iteration order
   leaking into the file, no timestamps, no absolute paths.
3. **Never guess silently.** Ambiguity is reported, not resolved by coin toss.
4. **Bounded memory.** Streaming and spooling, not "it fits on my machine".
5. **Facts, not verdicts.** The graph says what the code contains; callers decide
   what it means.

## Prior art

[rust-graph-research.md](rust-graph-research.md) covers the tools surveyed before
and after this was written: licences, language coverage, schemas, incremental
updates, memory and MCP interfaces, what was rejected and why. No code from any
of them is included here.

## Contributing

Build, run the tests, and keep the output deterministic:

```bash
cargo test --release
cargo test --release --target x86_64-unknown-linux-musl
```

A language is a table row plus a fixture; a resolution strategy needs a test that
fails without it. If you add a dependency, the change will be rejected — that is
the point of the project, not a technicality.

## License

GNU Affero General Public License v3.0. See [LICENSE](LICENSE).

AGPL, not MIT, on purpose: this engine is meant to stay open. Anyone who
runs a modified rust-graph as a network service must publish their changes,
which is the point of building it in public and keeping the analyser that
consumes it private.

## Our stack

Built inside our own agent stack and recommended alongside it:

- [tool-call-compactor](https://github.com/ronisaguey-ux/tool-call-compactor) — one MCP entry point for an agent: grouped tools, budgeted results, a single config line.
- [wake-condom](https://github.com/ronisaguey-ux/wake-condom) — delivers a wake into a pinned agent session, budget-checked and quiet-hours aware.
- [commit-condom](https://github.com/ronisaguey-ux/commit-condom) — the pre-push gate these commits go through: file and line caps, conventional subjects, secret scan.
- [token-condom](https://github.com/ronisaguey-ux/token-condom) — trims tool output (JSON, logs, tables) before it reaches the model.
- [memory-condom](https://github.com/ronisaguey-ux/memory-condom) — append-only agent memory rendered into AGENTS.md, artifacts for the long text.
- [secret-condom](https://github.com/ronisaguey-ux/secret-condom) — keeps credentials out of the tree and out of every diff.
- [free-ai](https://github.com/ronisaguey-ux/free-ai) — the fallback model lane when the paid provider is down or rate-limited.

This project still runs standalone, but outside that stack you re-wire delivery, model fallback and
the commit gate yourself.
