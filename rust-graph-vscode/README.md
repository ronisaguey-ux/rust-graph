# rust-graph-vscode

Thin VS Code client for [rust-graph-lsp](https://github.com/ronisaguey-ux/rust-graph/tree/feat/rust-graph-lsp/rust-graph-lsp). It spawns the LSP
over stdio and exposes graph navigation, diagnostics, hover, rename and
completion inside VS Code. No LSP logic lives in the extension.

## Features

- Spawns and manages `rust-graph-lsp` over stdio for the open workspace folder.
- Registers the language client for all 43 rust-graph languages (91 extensions
  by default).
- Surfaces parse-level diagnostics published by the LSP under the
  `rust-graph` diagnostic collection.
- Status bar item `$(database) rust-graph: <state>` (off, loading, ready
  (<N> symbols), error); click opens the status details output channel.
- Commands:
  - `rust-graph: Restart LSP` (`rustGraph.restart`)
  - `rust-graph: Rebuild Graph` (`rustGraph.rebuild`) — triggers a full
    rebuild through the LSP (`workspace/executeCommand` → `rustGraph.serverRebuild`).
  - `rust-graph: Show Status` (`rustGraph.showStatus`) — binary paths, version,
    workspace root, files, symbols, edges, last build duration.
- Save forwarding: with `rustGraph.rebuildOnSave` on, saves of matching files
  are forwarded to the LSP as `workspace/didChangeWatchedFiles`; the LSP
  debounces and rebuilds. On rebuild failure the extension shows one warning
  toast per failure burst and keeps the previous graph.
- Crash handling: unexpected LSP stops are retried at most 3 times with
  backoff (1s, 2s, 4s), then an error notification offers "Restart LSP".
- Binary lookup: `rustGraph.lspPath` → `PATH` → extension `bin/<platform>-<arch>/`
  → extension `bin/`. The same lookup resolves `rust-graph` for
  `rustGraph.binaryPath`; the resolved path is passed to the LSP as
  `RUST_GRAPH_BIN`.

## Settings

| Setting | Type | Default | Description |
|---|---|---|---|
| `rustGraph.lspPath` | string | `""` | Path to `rust-graph-lsp`. Empty = auto-detect. |
| `rustGraph.binaryPath` | string | `""` | Path to `rust-graph` (used by the LSP for rebuilds). Empty = auto-detect. |
| `rustGraph.rebuildOnSave` | boolean | `true` | Forward save events to the LSP for index refresh. |
| `rustGraph.enabledLanguages` | array | all 91 extensions | Extensions for which the client activates. |
| `rustGraph.trace` | `off` \| `messages` \| `verbose` | `off` | LSP client trace level. |

## Build, test, package

```sh
cd rust-graph-vscode
npm install
npm run compile
npm test                 # unit tests (config, binary resolution, documentSelector)
npm run test:integration # VS Code 1.85.2 Extension Host test with a real LSP
npx vsce package         # produces rust-graph-vscode-0.1.0.vsix
```

Integration tests use `@vscode/test-electron`; it downloads VS Code 1.85.2
into `.vscode-test/` on first run. Point the test at binaries with
`RG_LSP_BIN` and `RG_GRAPH_BIN`, or let it find the workspace debug builds.

## Scope (v1)

- No embedded LSP logic; all queries are answered by `rust-graph-lsp`.
- No custom tree views, webviews or visual graph rendering.
- No marketplace publishing in v1; install the local `.vsix`.
- No bundled binaries in v1; point settings at a built binary (bundled layout
  `bin/<platform>-<arch>/` is already supported by the resolver).
- Completion, hover and rename work only as far as the LSP advertises them
  (initialization sends `{ completion: true, rename: true }`).
