# rust-graph

A code knowledge graph for **43 languages** in one static binary, with no parser libraries and no crates — the Rust standard library only.

It walks a source tree, lexes each file once, and writes one JSON document with what it found: symbols, calls, imports and per-function value flow. It reports facts and does not judge them. It has no idea what a source, sink or vulnerability is; a reader decides that from the facts.

- **Zero dependencies.** `cargo build` needs only a Rust toolchain. No `tree-sitter`, no `serde`, no `regex`; the SHA-256, JSON writer and lexer live here.
- **Deterministic.** The same tree produces the same bytes on any machine.
- **Bounded.** Facts spool to disk while the walk runs and the JSON is streamed out, so peak memory does not scale with graph size.
- **Honest edges.** Every edge says whether the source states it (`EXTRACTED`) or a heuristic chose it (`INFERRED`, strategy named). Ambiguity is reported as `unresolved`, never guessed.

## Why it exists

Most code-graph tools assume a C toolchain and a parser library per language, an embedding database, or a hosted service. That is a poor trade for a build box that must stay small, offline and reproducible. rust-graph is the opposite bet: one binary you can `scp` anywhere, that reads a tree in a fraction of a second and writes a file you can grep, diff and archive.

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
| `report.md` | short human summary: counts, languages, how calls resolved |
| `facts.pack` | per-file fact cache, opaque and safe to delete |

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

`Fallback files` is how many files of that language fell back to the lexer in the last full sweep, and `Loss rows` is what they cost. `—` means the language was under the file gate and its rows were not counted separately.

| Language | Extensions | Files with fallback | Loss rows |
|:--|:--|--:|--:|
| C | `.c` `.h` | 0 | 0 |
| C++ | `.cc` `.cpp` `.cxx` `.hh` `.hpp` `.hxx` `.ipp` | 111 | 2 |
| C# | `.cs` | 764 | 214 |
| Clojure | `.clj` `.cljc` `.cljs` | 106 | — |
| COBOL | `.cbl` `.cob` `.cpy` | 70 | — |
| Crystal | `.cr` | 1,496 | 69 |
| D | `.d` | 412 | 159 |
| Dart | `.dart` | 3,816 | 499 |
| Elixir | `.ex` `.exs` | 479 | 3,507 |
| Elm | `.elm` | 0 | — |
| Erlang | `.erl` `.hrl` | 381 | 118 |
| F# | `.fs` `.fsx` | 114 | — |
| Fortran | `.f` `.f03` `.f08` `.f90` `.f95` `.for` | 236 | 2,186 |
| Go | `.go` | 74 | 43 |
| Groovy | `.gradle` `.groovy` | 80 | — |
| Haskell | `.hs` `.lhs` | 155 | 4 |
| Java | `.java` | 50 | 33 |
| JavaScript | `.js` `.jsx` `.mjs` `.cjs` | 0 | 0 |
| Julia | `.jl` | 7 | — |
| Kotlin | `.kt` `.kts` | 601 | 108 |
| Lua | `.lua` | 10 | 8 |
| MATLAB | `.m` (by content) | 0 | — |
| Nim | `.nim` | 290 | 71 |
| Objective-C | `.mm` `.m` (by content) | 16 | 0 |
| OCaml | `.ml` `.mli` | 20 | — |
| Pascal | `.pas` `.pp` `.dpr` | 2,715 | 824 |
| Perl | `.pl` `.pm` | 9 | — |
| PHP | `.php` `.phtml` | 675 | 1,330 |
| PowerShell | `.ps1` `.psm1` | 23 | 1 |
| Python | `.py` `.pyi` | 16 | 8 |
| R | `.r` `.rmd` | 826 | 6,625 |
| Ruby | `.rb` `.rake` `.gemspec` | 948 | 2,034 |
| Rust | `.rs` | 26 | — |
| Scala | `.sc` `.scala` | 82 | — |
| Shell | `.sh` `.bash` `.zsh` `.ksh` | 436 | 468 |
| Solidity | `.sol` | 139 | 184 |
| SQL | `.sql` `.ddl` | 209 | 6 |
| Swift | `.swift` | 68 | — |
| Tcl | `.tcl` | 522 | 3 |
| TypeScript | `.ts` `.tsx` `.mts` `.cts` | 28 | — |
| Visual Basic | `.vb` `.bas` `.cls` `.vbs` | 73 | 0 |
| Zig | `.zig` | 3,622 | 1,828 |
| AWK | `.awk` | 284 | 883 |

Adding a language means adding rows to one table (`src/langs.rs`) — extension, tag, keyword sets, comment style, definition patterns. No grammar to generate, no build step.

## Where the work stands

There are two readers, held to each other by a guard: a one-pass lexer that reads every language, and a CST parser behind `--deep` with a grammar and a fact table for **all 43 languages**. Only Python, JavaScript, TypeScript, Rust and Clojure are chosen by `auto`; the other languages parse and then stay on the lexer path until their CST record reliably beats it.

The gates that decide whether a language is done (`docs/TARGETS.md`):

| gate | value |
|:--|--:|
| LOC-weighted fallback per language | ≤ 2% |
| file-weighted fallback per language | ≤ 5% |
| corpus-wide LOC lost | ≤ 0.5% |
| largest single FRCE class | ≤ 20% of remaining losses |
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
2. **Deterministic output.** Same tree, same bytes — no hash-map order, timestamps or absolute paths.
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
