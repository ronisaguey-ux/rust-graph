# rust-graph

A code knowledge graph for **43 languages** in one static binary, with no parser libraries and no crates — the Rust standard library only.

It walks a source tree, lexes each file once, and writes one JSON document with what it found: symbols, calls, imports and per-function value flow. It reports facts and does not judge them. It has no idea what a source, sink or vulnerability is; a reader decides that from the facts.

- **Zero dependencies.** `cargo build` needs only a Rust toolchain. No `tree-sitter`, no `serde`, no `regex`; the SHA-256, JSON writer and lexer live here.
- **Deterministic.** The same tree produces the same graph on any machine and with any number of threads. Only `micros`, the time spent on each file, differs between runs.
- **Bounded.** Facts spool to disk while the walk runs and the JSON is streamed out, so peak memory does not scale with graph size.
- **Honest edges.** Every edge says whether the source states it (`EXTRACTED`) or a heuristic chose it (`INFERRED`, strategy named). Ambiguity is reported as `unresolved`, never guessed.

## Why it exists

Most code-graph tools assume a C toolchain and a parser library per language, an embedding database, or a hosted service. That is a poor trade for a build box that must stay small, offline and reproducible. rust-graph is the opposite bet: one binary you can `scp` anywhere, that reads a tree in a fraction of a second and writes a file you can grep, diff and archive.

## Quick start

```bash
git clone https://github.com/ronisaguey-ux/rust-graph
cd rust-graph

cargo build --release --features "deep parser"
./target/release/rust-graph build path/to/repo
```

`deep parser` adds the CST parsers. Without it, `cargo build --release` gives a smaller binary that reads every language with the lexer only.

Three files land in `path/to/repo/.rust-graph/`:

| File | What it is |
|:--|:--|
| `graph.json` | the graph, schema below |
| `report.md` | short human summary: counts, languages, how calls resolved |
| `facts.pack` | per-file fact cache, opaque and safe to delete |

For a fully static binary (no libc, runs on any Linux of the same architecture):

```bash
cargo build --release --features "deep parser" --target x86_64-unknown-linux-musl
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
| `--stdout` | Stream the graph to standard output; write nothing. |
| `--cache DIR` | Keep the per-file fact cache here instead of `<root>/.rust-graph/cache`. |
| `--no-cache` | Parse everything; write no cache. |
| `--max-files N` | Stop after N files and set `truncated: true`. |
| `--max-file-bytes N` | Skip files larger than N bytes and count them in `too_large`. |

`languages` prints one line per extension: `extension`, `tag`, `name`. It is the authoritative list and always matches the lexer: **43 languages, 91 extensions**.

Exit status is `0` on success and `2` on a usage error, an unreadable root or an unwritable output path. A tree with no files is a success with an empty graph.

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

Paths are relative to the root and use `/` on every platform, so two graphs of the same tree compare equal regardless of where they were checked out. Symbol ids are `<path>:<qualified name>`; the qualified name includes the owner for methods (`app/views.py:B.get`).

`truncated` is true when `--max-files` stopped the walk and `too_large` counts files skipped by `--max-file-bytes`. **Check both before trusting a graph as whole** — a truncated graph is a partial answer.

### What an edge means

| Field | Values |
|:--|:--|
| `kind` | `call`, `inherit`, `include` |
| `tag` | `EXTRACTED` — an import or same-file definition states it; `INFERRED` — a heuristic chose the target |
| `strategy` | the heuristic that ran: `import`, `same-file`, `same-directory`, `qualified`, `unique-name`, `export-map` |
| `line` | where the call appears, 1-based |

A call name with more than one plausible target goes to `unresolved` with the candidates, never to `edges`.

### Value flow

`flows` holds, per function, the local events (`assign`, `param`, `return`, `call`) and the calls it makes, in source order — enough to ask "does this parameter reach that call" without a type system. It is not a dataflow solution: no aliasing beyond direct assignment, no points-to analysis, no interprocedural fixpoint.

## Languages

43 languages, 91 extensions. `.m` is resolved by content — Objective-C and MATLAB look alike at a glance and do not at the first line.

`Total files` is every file found for that language in the last full sweep; `Files with fallback` is how many of them fell back to the lexer, and `Loss rows` is what they cost. `—` means the language was under the file gate and its rows were not counted separately.

| Language | Extensions | Total files | Files with fallback | Loss rows |
|:--|:--|--:|--:|--:|
| C | `.c` `.h` | 1,849 | 0 | 0 |
| C++ | `.cc` `.cpp` `.cxx` `.hh` `.hpp` `.hxx` `.ipp` | 514 | 1 | 1 |
| C# | `.cs` | 22,100 | 30 | 20 |
| Clojure | `.clj` `.cljc` `.cljs` | 348 | 0 | 0 |
| COBOL | `.cbl` `.cob` `.cpy` | 3,576 | 11 | 4 |
| Crystal | `.cr` | 899 | 1 | 1 |
| D | `.d` | 441 | 2 | 2 |
| Dart | `.dart` | 4,830 | 825 | 8 |
| Elixir | `.eex` `.ex` `.exs` `.heex` | 698 | 3 | 0 |
| Elm | `.elm` | 239 | 0 | 0 |
| Erlang | `.erl` `.hrl` | 4,335 | 47 | 3 |
| F# | `.fs` `.fsx` | 323 | 4 | 5 |
| Fortran | `.f` `.f03` `.f08` `.f90` `.f95` `.for` | 2,261 | 0 | 0 |
| Go | `.go` | 10,560 | 36 | 15 |
| Groovy | `.gradle` `.groovy` | 3,513 | 1 | 0 |
| Haskell | `.hs` `.lhs` | 764 | 1 | 0 |
| Java | `.java` | 4,753 | 21 | 5 |
| JavaScript | `.cjs` `.js` `.jsx` `.mjs` | 1,105 | 0 | 0 |
| Julia | `.jl` | 238 | 1 | 1 |
| Kotlin | `.kt` `.kts` | 8,780 | 44 | 26 |
| Lua | `.lua` | 669 | 3 | 0 |
| MATLAB | `.m` (by content) | 1,641 | 109 | 129 |
| Nim | `.nim` | 379 | 0 | 0 |
| Objective-C | `.mm` `.m` (by content) | 2,445 | 768 | 762 |
| OCaml | `.ml` `.mli` | 355 | 6 | 6 |
| Pascal | `.dpr` `.pas` `.pp` | 3,670 | 31 | 12 |
| Perl | `.pl` `.pm` | 345 | 63 | 6 |
| PHP | `.php` `.phtml` | 2,925 | 142 | 54 |
| PowerShell | `.ps1` `.psm1` | 2,459 | 305 | 307 |
| Python | `.py` `.pyi` | 2,323 | 3 | 2 |
| R | `.r` `.rmd` | 1,148 | 13 | 11 |
| Ruby | `.gemspec` `.rake` `.rb` | 2,001 | 18 | 28 |
| Rust | `.rs` | 94 | 3 | 30 |
| Scala | `.sc` `.scala` | 798 | 0 | 0 |
| Shell | `.bash` `.ksh` `.sh` `.zsh` | 583 | 192 | 200 |
| Solidity | `.sol` | 442 | 0 | 0 |
| SQL | `.ddl` `.sql` | 250 | 68 | 0 |
| Swift | `.swift` | 891 | 52 | 23 |
| Tcl | `.tcl` | 927 | 21 | 1 |
| TypeScript | `.cts` `.mts` `.ts` `.tsx` | 1,101 | 0 | 0 |
| Visual Basic | `.bas` `.cls` `.vb` `.vbs` | 13,702 | 135 | 81 |
| Zig | `.zig` | 15,005 | 1,739 | 47,291 |
| AWK | `.awk` | 810 | 300 | 135 |

Adding a language means adding rows to one table (`src/langs.rs`) — extension, tag, keyword sets, comment style, definition patterns. No grammar to generate, no build step.

## How it compares

rust-graph is not a parser runtime that hands you a CST and a query language. It is a finished code-graph builder: language detection, a grammar and fact table for every language, cross-file resolution, and a JSON writer all ship in one dependency-free binary. The four projects below are the usual Rust building blocks people reach for when they need to parse source — none of them produces a code graph by itself.

| | **rust-graph** | tree-sitter | mesquite | arborium | tree-sitter-language-pack |
|:--|:--|:--|:--|:--|:--|
| **What it is** | finished code-graph builder | C parser runtime + Rust bindings | pure-Rust port of tree-sitter 0.25.10 | tree-sitter grammar bundle + syntax highlighter | grammar downloader + per-file outline extractor |
| **Version benchmarked** | 0.2.2 | 0.27.3 | 0.26.1 | 2.18.2 | 2.2.0 |
| **Languages built in** | **43 languages, 91 extensions** — grammar + fact table each | separate grammar crate per language (official grammars cover dozens; you choose and compile each) | 58 ported grammars, one crate each | ~70 grammars | 426 grammars |
| **Per-language work to add a language** | one table row | find/compile grammar crate, write queries and extraction | find/compile grammar crate | find/compile grammar crate | (grammar already listed) |
| **Runtime dependencies** | none — `std` only | tree-sitter runtime + grammar crates | mesquite runtime + grammar crates | tree-sitter runtime + arborium grammars | tree-sitter runtime + downloaded parser libraries |
| **C compiler needed to build** | no | yes | no | yes | yes (`cc` build script) |
| **Works offline after build** | yes | yes | yes | yes | **no** — first `parser(lang)` downloads it; cached afterwards |
| **Single binary / CLI** | yes: `rust-graph build <root>` | library; CLI is for grammar development, not analysis | library only | library + `arborium-cli` (highlighting only) | library only |
| **Symbol extraction out of the box** | yes: functions, methods, classes, structs, interfaces, traits, modules, macros | no — write queries/AST walks per language | no — query API, you write the extraction | no — syntax highlighting only | partial: per-file functions/classes/imports/symbols |
| **Cross-file call graph** | yes: `call`, `inherit`, `include` edges tagged `EXTRACTED` or `INFERRED` with strategy | no | no | no | no |
| **Import resolution** | yes: exact, module-relative, package-root, unique-name; ambiguous targets go to `unresolved` | no | no | no | no |
| **Per-function value flow** | yes: ordered `assign`/`param`/`return`/`call` events per function | no | no | no | no |
| **Dual-reader fact-loss guard** | yes: lexer record vs CST record compared per file; fallback + loss rows counted | no | no | no | no |
| **Incremental reparse** | no — content-hash fact cache skips unchanged files instead | yes (tree edit + reparse) | yes (ported) | inherited from tree-sitter | yes |
| **Query/pattern DSL** | no — JSON output is greppable; edges/ambiguity explicit | yes (S-expression queries) | yes (ported) | highlight/injection queries | no S-expression API exposed |
| **Error recovery** | per-file lexer fallback, `degraded`/fallback counts in output | error nodes | error nodes | error nodes | error nodes |
| **Deterministic output** | same JSON across machines and thread counts, apart from the `micros` timings | tree deterministic, output up to you | same | HTML/theme added | per-file parse only |
| **Conformance / test corpus** | gates in `docs/TARGETS.md`, corpus45 sweep, conformance + fuzz crates | per-grammar tests | differential tests vs C | grammar tests | crate tests |
| **License** | AGPL-3.0 | MIT | MIT | MIT OR Apache-2.0 | MIT |

**Why rust-graph wins.** tree-sitter is a parser runtime, not an answer: you still supply language detection, a query per grammar, extraction rules, import and call resolution, and storage, and each language needs its own glue and has no shared fact model. mesquite is a careful, safe port of tree-sitter 0.25.10 — no C, true — but only 58 grammars, one crate per language, and it is still only a CST/query library with no extraction, no resolution and no CLI; it trails upstream to a pinned old version. arborium is a syntax-highlighting bundle: it wraps tree-sitter's C grammars for editors and HTML, with no symbol model and no graph. tree-sitter-language-pack buys 426 grammars by downloading compiled parser libraries on first use (so it needs network and a cache), and even its outline extraction stops at the single file — no calls, imports or flow across files. Capability coverage without semantics is not a code graph.

**What rust-graph does not have.** It is a batch graph builder, not an editor engine: there is no incremental reparse (unchanged files are skipped by SHA-256 instead) and no S-expression query language (the JSON graph is the interface).

## Benchmarks

Measured 2026-12-26 on the Acer box: Linux x86-64, AMD Ryzen 5 7520U (8 logical CPUs), rustc 1.97.1. **rust-graph** is the in-tree release binary built from this branch with `--features deep,parser` (profile `release`, opt-level 3, fat LTO, codegen-units 1, static musl target); it parses and resolves files across worker threads (one per logical CPU by default) with a per-thread size-class allocator. It is invoked as `rust-graph build <root> --no-cache --stdout` with stdout on /dev/null. It runs the whole pipeline for every file: directory walk, language detection, lexing or CST parse, fact extraction, cross-file resolution and JSON serialisation. The four tree-sitter-family harnesses each parse the same file manifest in-process after loading the bytes into memory, three timed passes after a warm-up, reporting the median. That is a parser-only job (plus each library own extraction where it has one); it is **not** an end-to-end code-graph builder. The MB/s columns compare how fast each library does the work it actually ships, and rust-graph pays for walk, facts, resolution and output inside its number. Run the caveat with the table: higher is better, and rust-graph is not given credit for the work the others do not do.
rust-graph skips files larger than its default 2 MiB limit and reports them as `too_large`; the single 8.4 MB file in the large scenario was measured with `--max-file-bytes 67108864` so it is actually parsed.

### All 10 scenarios at a glance — end-to-end throughput in MB/s (higher is better)

| # | Scenario | Files | Size | rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--:|:--|--:|--:|:--:|:--:|:--:|:--:|:--:|
| 1 | Python corpus | 2,512 | 38.2 MB | 8.1 | 9.7 | 12.2 | 9.3 | 9.7 |
| 2 | JavaScript corpus | 1,102 | 8.7 MB | 4.0 | 12.1 | 15.9 | 11.5 | 12.2 |
| 3 | TypeScript corpus | 1,099 | 6.0 MB | 2.8 | 9.9 | 13.2 | 9.4 | 9.8 |
| 4 | Rust corpus | 91 | 1.7 MB | 7.5 | 10.9 | 14.7 | 10.1 | 10.2 |
| 5 | C corpus | 1,842 | 11.4 MB | 21.5 | 3.9 | 0.7 | 3.8 | 5.7 |
| 6 | Bash corpus | 166 | 988.4 KB | 20.6 | 6.2 | 14.9 | 6.3 | 11.5 |
| 7 | Polyglot (6 languages mixed) | 6,812 | 66.9 MB | 6.0 | 7.8 | 3.2 | 7.7 | 8.9 |
| 8 | One large Python file | 1 | 8.4 MB | 0.2 | 9.5 | 11.6 | 9.1 | 9.6 |
| 9 | 2,000 tiny Python files | 2,000 | 65.8 KB | 1.1 | 6.1 | 7.1 | 5.8 | 6.0 |
| 10 | Error recovery (broken Python) | 300 | 2.1 MB | 9.6 | 8.6 | 10.6 | 8.4 | 9.0 |

### Per-language detail

| Language | Files | Size | rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--|--:|--:|:--:|:--:|:--:|:--:|:--:|
| Python | 2,512 | 38.2 MB | 8.1 | 9.7 | 12.2 | 9.3 | 9.7 |
| JavaScript | 1,102 | 8.7 MB | 4.0 | 12.1 | 15.9 | 11.5 | 12.2 |
| TypeScript | 1,099 | 6.0 MB | 2.8 | 9.9 | 13.2 | 9.4 | 9.8 |
| Rust | 91 | 1.7 MB | 7.5 | 10.9 | 14.7 | 10.1 | 10.2 |
| C | 1,842 | 11.4 MB | 21.5 | 3.9 | 0.7 | 3.8 | 5.7 |
| Bash | 166 | 1.0 MB | 20.6 | 6.2 | 14.9 | 6.3 | 11.5 |

### Polyglot corpus detail

| Metric | rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--|:--:|:--:|:--:|:--:|:--:|
| Throughput (MB/s) | 6.0 | 7.8 | 3.2 | 7.7 | 8.9 |
| Files per second | 616 | 795 | 323 | 783 | 910 |
| Peak RSS (MB) | 259.5 | 85.5 | 88.5 | 86.7 | 88.6 |

### Large single file (8.4 MB Python)

| Metric | rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--|:--:|:--:|:--:|:--:|:--:|
| Per-file latency | 38,015 ms | 891 ms | 727 ms | 926 ms | 876 ms |
| Throughput (MB/s) | 0.22 | 9.47 | 11.59 | 9.14 | 9.62 |
| Peak RSS (MB) | 180.5 | 243.1 | 287.4 | 243.2 | 244.0 |

### Error recovery — truncated and broken Python files

| Metric | rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--|:--:|:--:|:--:|:--:|:--:|
| Throughput (MB/s) | 9.6 | 8.6 | 10.6 | 8.4 | 9.0 |
| Files per second | 1,373 | 1,223 | 1,510 | 1,199 | 1,290 |
| Files flagged with errors | n/a | 300 | 300 | 300 | 300 |

### Many tiny files (2,000 Python files ~40 bytes each)

| Metric | rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--|:--:|:--:|:--:|:--:|:--:|
| Files per second | 34,513 | 185,951 | 214,704 | 175,113 | 183,285 |
| Throughput (MB/s) | 1.14 | 6.12 | 7.06 | 5.76 | 6.03 |

### Cold start — process launch plus one tiny Python file (median ms, lower is better)

| rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--:|:--:|:--:|:--:|:--:|
| 2.1 | 1.33 | 2.91 | 1.71 | 9.03 |

### Peak memory on the polyglot run (MB, VmHWM, lower is better)

| rust-graph | tree-sitter | mesquite | arborium | language-pack |
|:--:|:--:|:--:|:--:|:--:|
| 259.5 | 85.5 | 88.5 | 86.7 | 88.6 |

## Where the work stands

There are two readers, held to each other by a guard: a one-pass lexer that reads every language, and a CST parser behind `--deep` with a grammar and a fact table for **all 43 languages**. `auto`, the default, uses the CST parser for five of them: Python, JavaScript, TypeScript, Rust and Clojure.

The other 38 have fact tables too, and `--deep` runs them. `auto` leaves them on the lexer because their CST record still misses facts that the lexer finds in too many files. A language joins `auto` when its CST record reliably beats the lexer's, so the default does not trade facts for a syntax tree.

The gates that decide whether a language is done (`docs/TARGETS.md`):

| gate | value |
|:--|--:|
| LOC-weighted fallback per language | ≤ 2% |
| file-weighted fallback per language | ≤ 5% |
| corpus-wide LOC lost | ≤ 1% |
| largest single FRCE class | ≤ 30% of remaining losses |
| FRCE unclassified | < 3% |

Every attempt reports both weightings, before and after. A change that improves one and worsens the other is reverted. The gates decide when a language is done, not the raw count: files only leave the fallback list when a file loses its *last* loss, so the loss-row count is the honest progress bar.

## How it works

```
walk  →  lex  →  parse  →  facts  →  resolve  →  stream JSON
```

1. **Walk.** Deterministic order, symlinks not followed, binary and oversized files skipped and counted. Content is hashed as it is read.
2. **Lex.** One pass per file with a per-language table: strings, comments, numbers, identifiers. No syntax tree.
3. **Parse.** Block and scope tracking finds definitions (function, method, class, struct, interface, trait, module, macro) and the calls inside them.
4. **Facts.** Each file's symbols, imports, calls and flows go to the cache keyed by its SHA-256, so an unchanged file is never lexed twice.
5. **Resolve.** Imports first (exact, then module-relative, then package root), then same-file, same-directory, then a unique name across the tree. Anything ambiguous stays unresolved.
6. **Stream.** Sources, symbols, edges, imports and flows are written in chunks.

**The guard.** `pipeline::loses` parses a file both ways and compares the records fact by fact — imports, symbols, calls, class bindings, and the shape of every flow event. Any loss keeps the lexer's record and is counted as a fallback; the JSON says which path won per file (`path_choice`) and the counts (`paths`). `--compare` prints both sides without choosing.

## Caching

Facts are cached in one binary pack, `<root>/.rust-graph/facts.pack`: a magic header, the fact-format version, then one row per path with its SHA-256 and its facts. A rebuild re-hashes every file, reuses unchanged rows, parses only the rest, then re-resolves the whole tree. The pack is versioned, so a pack from another fact format is ignored and the tree re-parsed; a torn or unreadable pack is treated the same way.

`git status` in an analysed repository will show `.rust-graph/` as untracked unless you add it to `.gitignore`.

## Plan

- [x] **Phase 0 — two readers, one guard.**
- [x] **Phase 1 — the first fact tables.** Python, JavaScript/TypeScript, Rust, Go and Java.
- [ ] **Phase 2 — per-language targets for all 43**, measured against the gates with a baseline recorded per language.
- [ ] **Phase 3 — close the remaining fact gaps** until every language's CST record beats the lexer.
- [ ] **Phase 4 — every language under the gates.**
- [ ] **Phase 5 — the parser gate across languages**, extending `tests/parser_gate.rs` beyond the pinned Python corpora.
- [ ] **Phase 6 — the blind sample**: a sealed repository slice, measured cold, on every language.

## Design rules

1. **No crates, ever.** A dependency is a supply-chain surface and a build requirement.
2. **Deterministic output.** Same tree, same graph — no hash-map order, dates or absolute paths. The one exception is `micros`, how long each file took.
3. **Never guess silently.** Ambiguity is reported, not resolved by coin toss.
4. **Bounded memory.** Streaming and spooling, not "it fits on my machine".
5. **Facts, not verdicts.** The graph says what the code contains; callers decide what it means.

## Prior art

[rust-graph-research.md](rust-graph-research.md) covers the tools surveyed before and after this was written: licences, language coverage, schemas, incremental updates, memory and MCP interfaces, what was rejected and why. No code from any of them is included here.

## Contributing

Build, run the tests, and keep the output deterministic:

```bash
cargo test --release
cargo test --release --target x86_64-unknown-linux-musl
```

A language is a table row plus a fixture; a resolution strategy needs a test that fails without it. A dependency will be rejected — that is the point of the project.

## License

GNU Affero General Public License v3.0. See [LICENSE](LICENSE). AGPL, not MIT, on purpose: anyone who runs a modified rust-graph as a network service must publish their changes.
