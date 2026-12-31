# rust-graph

<img src="assets/logo.svg" alt="rust-graph logo" width="160">

A code knowledge graph for **43 languages** in one static binary — Rust standard
library only, no parser libraries and no crates.

It walks a source tree, lexes each file once, and writes one JSON document with
what it found: symbols, calls, imports and per-function value flow. It reports
facts and does not judge them; there is no idea of a source, sink or
vulnerability. A reader decides that from the facts.

- **Zero dependencies.** `cargo build` needs only a Rust toolchain. No tree-sitter, no serde, no regex; the SHA-256, JSON writer and lexer live here.
- **Deterministic.** The same tree produces the same graph on any machine and thread count, apart from the `micros` timings.
- **Bounded.** Facts spool to disk during the walk and JSON streams out, so peak memory does not scale with graph size.
- **Honest edges.** Every edge is `EXTRACTED` (the source states it) or `INFERRED` (a named heuristic chose it). Ambiguity is `unresolved`, never guessed.

## Quick start

```bash
git clone https://github.com/ronisaguey-ux/rust-graph
cd rust-graph

cargo build --release --features "deep parser"
./target/release/rust-graph build path/to/repo
```

`deep parser` adds the CST parsers. Without it, the binary is smaller and reads
every language with the lexer only. Three files land in `path/to/repo/.rust-graph/`:
`graph.json` (the graph), `report.md` (short summary) and `facts.pack` (per-file
fact cache, opaque and safe to delete).

For a fully static binary (no libc, same-architecture Linux):

```bash
cargo build --release --features "deep parser" --target x86_64-unknown-linux-musl
```

Write elsewhere or stream to stdout:

```bash
rust-graph build path/to/repo --out /tmp/graphs
rust-graph build path/to/repo --stdout | jq '.edges | length'
```

## Command line

```
rust-graph build <root> [--out DIR] [--stdout] [--cache DIR] [--no-cache]
                        [--max-files N] [--max-file-bytes N]
rust-graph languages
rust-graph parse-file <path> [--stdin]
rust-graph --version
```

| Flag | Meaning |
|:--|:--|
| `--out DIR` | Write `graph.json` here instead of `<root>/.rust-graph`. |
| `--stdout` | Stream the graph to standard output; write nothing. |
| `--cache DIR` | Keep the per-file fact cache here instead of `<root>/.rust-graph/cache`. |
| `--no-cache` | Parse everything; write no cache. |
| `--max-files N` | Stop after N files and set `truncated: true`. |
| `--max-file-bytes N` | Skip files larger than N bytes and count them in `too_large`. |

`languages` prints one line per extension: `extension`, `tag`, `name`. It is the
authoritative list and always matches the lexer: **43 languages, 91 extensions**.
Exit status is `0` on success and `2` on a usage error, an unreadable root or an
unwritable output path. A tree with no files is a success with an empty graph.

`parse-file` prints one file's facts as JSON (symbols, imports and same-file
calls), the same shape a build records for that file. It reads from `--stdin`
when given, otherwise from the path, and is used by the LSP's live mode.

## Editor integration (LSP and VS Code)

Two companion packages bring the graph into an editor without touching the core
binary:

- **`rust-graph-lsp`** — a standalone Language Server Protocol server over
  stdio. It loads a graph JSON into memory and serves navigation
  (`definition`, `references`, `documentSymbol`, `workspace/symbol`,
  call hierarchy), hover signatures + comment blocks, parse-level diagnostics,
  conservative rename (refuses ambiguous, inferred or unresolved cases),
  opt-in completion, and a live incremental mode that re-parses changed buffers
  through `rust-graph parse-file --stdin`. `--rebuild-on-save` debounces saves
  and re-runs a full build into a new index; `--live` switches
  `textDocumentSync` to Incremental.
- **`rust-graph-vscode`** — a thin VS Code client that spawns the LSP, registers
  all 43 languages, shows a status bar item with file/symbol counts, surfaces
  diagnostics, forwards saves for rebuild, and adds commands `rust-graph:
  Restart LSP`, `rust-graph: Rebuild Graph` and `rust-graph: Show Status`.
  It auto-detects the LSP binary (`rustGraph.lspPath`, then `PATH`, then the
  bundled `bin/`) and restarts a crashed server up to three times with backoff.

Build and run the server directly:

```sh
cargo build --release -p rust-graph-lsp
rust-graph-lsp --root path/to/repo [--graph graph.json] [--rebuild-on-save] [--live]
```

The server's own `rust-graph-lsp/README.md` documents settings, status
notifications and the honest benchmark caveats (query p99 ~29 ms passes, while
index load ~670 ms and resident memory ~224 MB currently miss the 200 ms / 47 MB
targets). The VS Code client is documented in `rust-graph-vscode/README.md`.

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

Paths are relative to the root and use `/` on every platform, so graphs compare
equal regardless of checkout path. Symbol ids are `<path>:<qualified name>`; the
qualified name includes the owner for methods (`app/views.py:B.get`).
`truncated` is true when `--max-files` stopped the walk and `too_large` counts
files skipped by `--max-file-bytes` — check both before trusting a graph as whole.

| Edge field | Values |
|:--|:--|
| `kind` | `call`, `inherit`, `include` |
| `tag` | `EXTRACTED` — an import or same-file definition states it; `INFERRED` — a heuristic chose the target |
| `strategy` | `import`, `same-file`, `same-directory`, `qualified`, `unique-name`, `export-map` |
| `line` | where the call appears, 1-based |

A call name with more than one plausible target goes to `unresolved` with the
candidates, never to `edges`.

`flows` holds, per function, local events (`assign`, `param`, `return`, `call`)
and the calls it makes in source order — enough to ask "does this parameter reach
that call" without a type system. It is not a dataflow solution: no aliasing
beyond direct assignment, no points-to analysis, no interprocedural fixpoint.

## Languages

43 languages, 91 extensions (C, C++, C#, Clojure, COBOL, Crystal, D, Dart, Elixir,
Elm, Erlang, F#, Fortran, Go, Groovy, Haskell, Java, JavaScript, Julia, Kotlin,
Lua, MATLAB, Nim, Objective-C, OCaml, Pascal, Perl, PHP, PowerShell, Python, R,
Ruby, Rust, Scala, Shell, Solidity, SQL, Swift, Tcl, TypeScript, Visual Basic,
Zig, AWK). `.m` is resolved by content — Objective-C and MATLAB look alike at a
glance and do not at the first line. Per-language extensions and last-sweep
fallback counts are in [docs/LANGUAGES.md](docs/LANGUAGES.md); `rust-graph
languages` is the authoritative live list. Adding a language is one table row in
`src/langs.rs` — extensions, tag, keyword sets, comment style, definition
patterns. No grammar to generate, no build step.

## How it compares

rust-graph is not a parser runtime handing you a CST and a query language. It is
a finished code-graph builder: language detection, a grammar and fact table for
every language, cross-file resolution and a JSON writer in one dependency-free
binary. The four projects below are the usual Rust building blocks people reach
for to parse source; none produces a code graph on its own.

| | **rust-graph** | tree-sitter | mesquite | arborium | tree-sitter-language-pack |
|:--|:--|:--|:--|:--|:--|
| **What it is** | finished code-graph builder | C parser runtime + Rust bindings | pure-Rust port of tree-sitter 0.25.10 | tree-sitter grammar bundle + syntax highlighter | grammar downloader + per-file outline extractor |
| **Version** | 0.2.2 | 0.27.3 | 0.26.1 | 2.18.2 | 2.2.0 |
| **Languages built in** | **43 languages, 91 extensions** — grammar + fact table each | separate grammar crate per language | 58 ported grammars, one crate each | ~70 grammars | 426 grammars |
| **Dependencies** | none — `std` only | tree-sitter runtime + grammar crates | runtime + grammar crates | runtime + arborium grammars | runtime + downloaded parser libraries |
| **C compiler / offline** | no C compiler; offline | C compiler; offline | no C compiler; offline | C compiler; offline | C compiler; **downloads** on first use |
| **Symbols & cross-file graph** | yes: functions, methods, classes, structs, interfaces, traits, modules, macros; `call`, `inherit`, `include` edges; import resolution; per-function value flow | no — write queries/AST walks per language | no — CST/query library only | no — highlighting only | partial: per-file outline; no calls, imports or flow across files |
| **Import resolution** | exact, module-relative, package-root, unique-name; ambiguous → `unresolved` | no | no | no | no |
| **Fact-loss guard** | lexer vs CST record compared per file; fallback + loss counts | no | no | no | no |
| **Incremental / caching** | SHA-256 fact cache skips unchanged files (full re-resolve) | tree edit + reparse | ported | inherited | yes |
| **Query DSL / error recovery** | JSON is the interface; per-file lexer fallback | S-expression queries, error nodes | queries, error nodes | highlight queries, error nodes | no S-expr API, error nodes |
| **License** | AGPL-3.0 | MIT | MIT | MIT OR Apache-2.0 | MIT |

**What it does not have.** The core binary is a batch graph builder, not an
editor engine: no query language (the JSON graph is the interface) and no live
incremental reparse in `build` itself (unchanged files are skipped by SHA-256).
Editor navigation, hover, diagnostics, rename, completion and live incremental
mode live in the companion `rust-graph-lsp` server and `rust-graph-vscode`
client described above. mesquite is a careful pure-Rust port
but only 58 grammars and no extraction, resolution or CLI, trailing upstream
0.25.10. arborium highlights syntax with no symbol model. tree-sitter-language-pack
needs network and a cache, and its outline stays single-file.

## Benchmarks

Measured 2026-12-28 on one laptop: Linux x86-64, AMD Ryzen 5 7520U (4 cores,
8 threads), rustc 1.97.1. Two questions, two tables. The first asks how fast each
project parses, which all five do. The second asks how fast a source tree becomes
a code graph, which only rust-graph does.

### Parsing only: MB/s on one thread (higher is better)

| Corpus | Files | Size | **rust-graph** | tree-sitter | mesquite | arborium | language-pack | vs fastest rival |
|:--|--:|--:|--:|--:|--:|--:|--:|--:|
| Python | 2,512 | 38.2 MB | **57.3** | 9.4 | 11.9 | 9.1 | 9.4 | 4.8× |
| JavaScript | 1,102 | 8.7 MB | **82.6** | 11.8 | 16.2 | 11.4 | 11.8 | 5.1× |
| TypeScript | 1,099 | 6.0 MB | **69.3** | 9.5 | 12.9 | 9.1 | 9.6 | 5.4× |
| Rust | 91 | 1.7 MB | **95.8** | 10.6 | 14.3 | 9.7 | 10.1 | 6.7× |
| C | 1,842 | 11.4 MB | **35.3** | 3.9 | 0.67 | 3.9 | 5.5 | 6.5× |
| Bash | 166 | 988.4 KB | **106.2** | 6.2 | 15.2 | 6.1 | 11.0 | 7.0× |
| One 8.4 MB Python file | 1 | 8.4 MB | **57.8** | 9.2 | 11.5 | 9.0 | 9.4 | 5.0× |
| 2,000 tiny Python files | 2,000 | 65.8 KB | **34.1** | 6.0 | 7.2 | 5.8 | 5.9 | 4.8× |
| Broken Python (error recovery) | 300 | 2.1 MB | **58.6** | 8.3 | 10.3 | 8.2 | 8.7 | 5.7× |

Same files, read into memory before the clock, one pinned core; one untimed pass,
then timed passes; MB/s is all bytes over the sum of timed parses (not the best
run); three processes per tool with rotated order, median shown; every tool built
with opt-level 3, fat LTO, one codegen unit. rust-graph runs via
`rust-graph-deep-scan bench LIST --rounds N`: source bytes in, complete syntax
tree out, no fact extraction in the number.

**Caveats.** The trees are not identical: rust-graph uses its own grammars built
for extracting facts, while the other four share tree-sitter grammars and node
types. Each tool uses its own API as intended, so rust-graph reuses one workspace
between files. Tools disagree on which files contain errors: Python 2 vs 3,
JavaScript 1 vs 0, TypeScript 3 vs 5 (11 for arborium), Rust 0 across all, C 26
vs 266, Bash 36 vs 18–20, 8.4 MB Python 0 vs 1, tiny Python 0 across all, broken
Python 300 across all.

Peak memory while parsing, MB (includes the source files every tool holds):

| Corpus | **rust-graph** | tree-sitter | mesquite | arborium | language-pack |
|:--|--:|--:|--:|--:|--:|
| Python | **46.7** | 52.6 | 58.9 | 52.6 | 54.8 |
| JavaScript | **12.8** | 14.4 | 18.3 | 14.2 | 16.4 |
| TypeScript | **10.5** | 13.9 | 17.6 | 13.9 | 16.2 |
| Rust | **6.5** | 12.7 | 16.9 | 13.5 | 16.0 |
| C | **23.8** | 24.1 | 29.7 | 23.9 | 26.1 |
| Bash | **5.2** | 9.8 | 14.2 | 9.8 | 12.2 |
| One 8.4 MB Python file | **91.7** | 243.2 | 288.0 | 243.1 | 244.3 |
| 2,000 tiny Python files | **2.9** | 3.8 | 7.5 | 3.9 | 6.1 |
| Broken Python (error recovery) | **6.1** | 9.8 | 14.5 | 10.0 | 11.9 |

### From a source tree to a code graph

| Tree | Files | Size | rust-graph, 8 threads | rust-graph, 1 thread | Wall time | Peak memory | tree-sitter | mesquite | arborium | language-pack |
|:--|--:|--:|--:|--:|--:|--:|:--:|:--:|:--:|:--:|
| Python | 2,510 | 38.2 MB | **13.6 MB/s** | 3.3 MB/s | 2.81 s | 123 MB | n/a | n/a | n/a | n/a |
| JavaScript | 1,102 | 8.7 MB | **6.8 MB/s** | 1.8 MB/s | 1.29 s | 128 MB | n/a | n/a | n/a | n/a |
| TypeScript | 1,099 | 6.0 MB | **6.0 MB/s** | 1.6 MB/s | 989 ms | 152 MB | n/a | n/a | n/a | n/a |
| Rust | 91 | 1.7 MB | **10.3 MB/s** | 2.8 MB/s | 164 ms | 36 MB | n/a | n/a | n/a | n/a |
| C | 1,842 | 11.4 MB | **36.7 MB/s** | 10.9 MB/s | 310 ms | 68 MB | n/a | n/a | n/a | n/a |
| Bash | 166 | 988.4 KB | **26.8 MB/s** | 12.7 MB/s | 37 ms | 11 MB | n/a | n/a | n/a | n/a |
| All six mixed | 6,810 | 66.9 MB | **11.5 MB/s** | 3.0 MB/s | 5.83 s | 222 MB | n/a | n/a | n/a | n/a |
| One 8.4 MB Python file | 1 | 8.4 MB | **2.3 MB/s** | 2.3 MB/s | 3.66 s | 187 MB | n/a | n/a | n/a | n/a |
| 2,000 tiny Python files | 2,000 | 65.8 KB | **1.3 MB/s** | 0.89 MB/s | 51 ms | 15 MB | n/a | n/a | n/a | n/a |
| Broken Python (error recovery) | 300 | 2.1 MB | **15.2 MB/s** | 4.5 MB/s | 138 ms | 25 MB | n/a | n/a | n/a | n/a |

**n/a**: the other four are parser libraries and do not ship the rest of the job
(file walk, language detection, symbol and call facts, cross-file resolution, a
JSON graph), so there is nothing to time. tree-sitter-language-pack detects
languages and outlines single files, but does not link files.

Runs are `rust-graph build TREE --no-cache --stdout`, median of five, from
directory walk to JSON. Do not compare with the parsing table: this is several
times more work per byte. `auto` read C and Bash with the lexer, and Python,
JavaScript, TypeScript and Rust with the CST parser; it fell back to the lexer
for 2 of 91 Rust files and 185 of 300 broken Python files. The 8.4 MB file needs
`--max-file-bytes 67108864` (default 2 MiB). The Python tree has two files fewer
because the walk skips directories named `venv`.

**What comes out.**

| Tree | Symbols | Edges | of which calls | across files | Rebuild, nothing changed |
|:--|--:|--:|--:|--:|--:|
| Python | 101,565 | 210,588 | 177,242 | 56,048 | 854 ms (cold 2.92 s) |
| JavaScript | 19,782 | 49,963 | 38,183 | 16,775 | 681 ms (cold 1.46 s) |
| TypeScript | 30,185 | 81,342 | 62,094 | 993 | 549 ms (cold 1.12 s) |
| Rust | 4,246 | 7,095 | 7,000 | 395 | 51 ms (cold 175 ms) |
| C | 9,954 | 43,592 | 43,592 | 29,595 | 182 ms (cold 323 ms) |
| Bash | 668 | 994 | 972 | 0 | 17 ms (cold 39 ms) |
| All six mixed | 166,400 | 393,685 | 329,194 | 103,931 | 2.41 s (cold 6.04 s) |

Every tree built with 8, 3 and 1 threads gave the same bytes apart from
`micros`. Rebuilds skip parsing for unchanged SHA-256 files; resolution still
runs over the whole tree. Median of three rebuilds, with one cold build.

## Where the work stands

Two readers are held to each other by a guard: a one-pass lexer that reads every
language, and a CST parser behind `--deep` with a grammar and fact table for
**all 43 languages**. `auto` (the default) uses the CST parser for Python,
JavaScript, TypeScript, Rust and Clojure; the other 38 stay on the lexer because
their CST record still misses facts in too many files. A language joins `auto`
only when its CST record reliably beats the lexer's.

Gates in `docs/TARGETS.md`: LOC-weighted fallback per language ≤ 2%,
file-weighted fallback per language ≤ 5%, corpus-wide LOC lost ≤ 1%, largest
single FRCE class ≤ 30% of remaining losses, FRCE unclassified < 3%. A change
that improves one weighting and worsens the other is reverted.

## How it works

```
walk  →  lex  →  parse  →  facts  →  resolve  →  stream JSON
```

1. **Walk.** Deterministic order, symlinks not followed, binary and oversized files skipped and counted; content hashed as read.
2. **Lex.** One pass per file with a per-language table: strings, comments, numbers, identifiers. No syntax tree.
3. **Parse.** Block/scope tracking finds definitions (function, method, class, struct, interface, trait, module, macro) and calls.
4. **Facts.** Symbols, imports, calls and flows go to the cache keyed by SHA-256; unchanged files are never lexed twice.
5. **Resolve.** Imports first (exact, module-relative, package root), then same-file, same-directory, then a unique tree-wide name. Ambiguity stays unresolved.
6. **Stream.** Sources, symbols, edges, imports and flows are written in chunks.

**The guard.** `pipeline::loses` parses a file both ways and compares records
fact by fact — imports, symbols, calls, class bindings, flow-event shapes. Any
loss keeps the lexer record and is counted as a fallback; JSON reports per-file
`path_choice` and `paths` counts. `--compare` prints both sides without choosing.

## Caching

Facts live in `<root>/.rust-graph/facts.pack`: magic header, fact-format
version, then one row per path with SHA-256 and facts. Rebuilds re-hash every
file, reuse unchanged rows, parse the rest, then re-resolve the whole tree. The
pack is written again only if a file changed, was added or is gone. A pack
from another fact format, or a torn/unreadable pack, is ignored and the tree is
re-parsed. `.rust-graph/` shows as untracked in `git status` unless ignored.

## Design rules

1. **No crates, ever.** A dependency is a supply-chain surface and a build requirement.
2. **Deterministic output.** Same tree, same graph — only `micros` differs.
3. **Never guess silently.** Ambiguity is reported, not resolved by coin toss.
4. **Bounded memory.** Streaming and spooling, not "it fits on my machine".
5. **Facts, not verdicts.** The graph says what the code contains; callers decide what it means.

## Prior art, contributing, license

[rust-graph-research.md](rust-graph-research.md) surveys the tools considered
before and after this was written: licences, coverage, schemas, incremental
updates, memory, MCP interfaces, and what was rejected and why. No code from any
of them is included.

Build and run the tests without breaking determinism:

```bash
cargo test --release
cargo test --release --target x86_64-unknown-linux-musl
```

A language is a table row plus a fixture; a resolution strategy needs a test that
fails without it. Dependencies will be rejected.

GNU Affero General Public License v3.0 — see [LICENSE](LICENSE). AGPL, not MIT,
on purpose: anyone running a modified rust-graph as a network service must
publish their changes.
