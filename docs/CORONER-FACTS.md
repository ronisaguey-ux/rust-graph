# Coroner facts

The six fact extensions Coroner (the dead-code scanner) reads from rust-graph,
behind the `coroner-facts` cargo feature. The feature is **off by default** and
implies `deep` and `parser`: every field is read off the CST, never inferred
from a token stream.

```bash
cargo build --release --features coroner-facts
cargo test  --release --features coroner-facts
```

The extraction lives in `src/deep_facts/coroner.rs`; the record types are in
`src/facts.rs` under `#[cfg(feature = "coroner-facts")]`. Nothing here rewrites
a fact the ordinary walk wrote: the fields ride in one additive file-level block
(`Facts::coroner`) holding the per-file metrics and one entry per symbol index.

## What is emitted

On a **sources** row, when the record came from the CST path:

```json
"comment_metrics": {"comment_lines": 12, "code_lines": 300, "identifier_overlap": 0.2500}
```

On a **symbols** row for a function whose `(line, end_line)` span matched a CST
node:

| key | what it says |
| --- | --- |
| `structure_metrics` | `loc`, `branch_count` (decision points; cyclomatic complexity is this + 1), `max_nesting_depth`, `param_count`, `is_forwarding_wrapper`, `empty_catch_spans`, `mutable_default_params` |
| `comment_metrics` | `comment_lines` (comment-only lines), `code_lines` (lines with code; a trailing comment does not make a line a comment), `identifier_overlap` (share of comment identifiers also written in code within three lines) |
| `resource_events` | ordered `{line, event, name, scoped}` with `event` one of `open`, `close`, `lock`, `unlock`; the per-language table maps callee names, and `with`/`using`/try-with-resources/`synchronized` guards emit a scoped open and close |
| `scope_refs` | `bindings` (`name`, `kind` `param`/`local`, `line`), `reads` and `writes` per spelling, `shadowed` (`[name, line, shadowed line]`), `unused_returns` (`[line, start, end]` of calls in statement position) |
| `cfg_blocks` | `terminators` in source order (`return`, `throw`, `break`, `continue`, `exit`, `goto`) and `literal_folds` (`[line, text, start, end]` of constant-false conditions) |
| `unreachable_spans` | `[first line, last line, start byte, end byte]` of statements after a terminator, and of bodies under a constant-false condition |
| `normalized_cst_hash` | canonical shape: comments and whitespace stripped, identifiers as first-occurrence `$v0`, `$v1`, ..., literals as `$STR`/`$NUM`/`$BOOL`/`$NULL`, hashed (FNV-1a 64) |
| `node_count` | non-trivial nodes the hash covered |

## v1 limits

- Only a record the CST won carries the fields. A file the pipeline emitted
  from the lexer has none, and the JSON row simply omits them.
- Per-symbol fields are attached to function symbols whose line span is a
  node's span. A symbol an augmenter recovered from a line (no node) gets none.
- The metrics are structural heuristics, each documented beside its code:
  no name resolution, no type inference, no cross-file work.
- `normalized_cst_hash` is computed for functions only in v1.
