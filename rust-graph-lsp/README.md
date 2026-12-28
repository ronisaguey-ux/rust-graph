# rust-graph-lsp

A standalone, editor-agnostic Language Server Protocol server for rust-graph.
It loads the graph JSON produced by `rust-graph build <root> --stdout` into an
in-memory index and answers editor queries over stdio.

## Build

```sh
cargo build --release -p rust-graph-lsp
```

## Run

```sh
rust-graph-lsp --root <path> [--graph <path/to/graph.json>] [--rebuild-on-save] [--live]
```

- `--root`: workspace root. If omitted, the root comes from the LSP
  `initialize` request (`rootUri`, `workspaceFolders[0].uri`, or `rootPath`).
- `--graph`: load an existing graph JSON instead of running a cold build.
- `--rebuild-on-save`: debounce `textDocument/didSave` and
  `workspace/didChangeWatchedFiles` for 250 ms and re-run
  `rust-graph build <root> --stdout`, then swap the index atomically. A failed
  rebuild is logged and the previous index stays live.
- `--live`: enable live mode (P5). `textDocumentSync` becomes Incremental and
  every `textDocument/didChange` re-parses the changed buffer through
  `rust-graph parse-file <path> --stdin` and patches that file's symbols,
  imports and same-file calls in the index. A batch rebuild still runs on save
  and remains the source of truth.
- `rust-graph` binary lookup: `RUST_GRAPH_BIN`, then a sibling `rust-graph`
  next to the LSP executable, then `rust-graph` on `PATH`.

`initialize` `initializationOptions` settings:

- `live`: bool — same as `--live`.
- `rename`: bool (default true) — advertise `prepareRename`/`rename`.
- `completion`: bool (default false, opt-in) — advertise completion.

## Features

P1 navigation:
- `textDocument/definition`
- `textDocument/references` (`includeDeclaration`)
- `textDocument/documentSymbol`
- `workspace/symbol`
- `callHierarchy/prepare`, `incomingCalls`, `outgoingCalls`
- `textDocument/publishDiagnostics` — parse-level, file-level count from the
  graph's source rows (`recoveries`/`deep_errors`), source `rust-graph`.

P2 hover:
- `textDocument/hover` — signature line + preceding comment block as Markdown;
  INFERRED edges carry an explicit note.

P3 conservative rename:
- `textDocument/prepareRename` / `textDocument/rename` — refuses (with a
  message explaining why) when any reference is INFERRED, when unresolved
  candidates share the name, when an import is not EXTRACTED, or when a
  string literal mentions the name.

P4 completion (opt-in):
- `textDocument/completion` / `completionItem/resolve` — scope-aware names
  (params, imports, same-file symbols, simple locals) and conservative member
  completion when the receiver's type is statically known; empty when unknown.

P5 live mode:
- `--live` incremental `didChange` path as described above.

Unresolved names return no result; they are never guessed. Edge tags
(`EXTRACTED` / `INFERRED`) travel in the LSP `data` field where the protocol
provides one.

## Performance

Measured with `cargo test --release -p rust-graph-lsp --test perf -- --nocapture`
(1000 files, 100k symbols, 100k edges, 23.5 MB graph JSON, 2026-12-28):

| Metric | Target | Measured |
|---|---|---|
| Index load | < 200 ms | ~670 ms (miss) |
| Index resident overhead | <= 2x JSON (~47 MB) | ~224 MB (miss) |
| Query p50 | < 5 ms | ~15 us (pass) |
| Query p99 | < 50 ms | ~29 ms (pass) |

Query latency targets are asserted in `tests/perf.rs`; load time and resident
memory are reported and currently miss their targets. The index keeps owned
`String` fields and duplicate edge maps, so load and memory are dominated by
string allocation and hashing. A compact/interned representation is the next
optimisation; it is not done yet.

Editor integration helpers:
- `workspace/executeCommand`: `rustGraph.serverRebuild` triggers a full
  rebuild through the watcher; `rustGraph.serverStatus` returns the current
  status payload.
- `rustGraph/status` notification: `{ state, version, root, files, symbols,
  edges, lastBuildMs, error }`, pushed on start, ready, rebuild success and
  rebuild failure. Used by `rust-graph-vscode` for its status bar.

## Honest caveats

- Incremental reparse in live mode is per-file and calls a single-file parse
  of the buffer; cross-file resolution is restored by the batch build on save.
  Batch rust-graph build remains the source of truth. The `parse-file`
  subcommand spawns a process per keystroke, so the <10 ms live target is not
  met under normal load; an in-process engine reparse is the follow-up.
- Index load time and memory targets are currently missed (see Performance).
- Completion is scope + member completion from static facts, not full
  IntelliSense; it does not synthesize types through generics, traits,
  overloads or dynamic dispatch. Specialist per-language LSPs remain better
  for complex type inference.
- Rename is conservative: it refuses when references are inferred or
  unresolved, and locates reference spans on the recorded line by token match.
- Diagnostics are parse-level (file-level counts), not type-level; error
  positions await the P1.5 fact-schema addition.

## Not implemented

No code actions/quick fixes, semantic tokens/syntax highlighting, completion
through generic/trait/dynamic dispatch, rename of INFERRED or unresolved
references, a bundled VS Code extension, or a query DSL.
