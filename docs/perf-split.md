# Build cost of the per-language facts split

Wall clock on the rented box, one clean target per command, 2026-12-15; shared box
under load 9-12, so a difference under ~20% is noise.

| command | (a) pre-split `810461e5` | (b) split `563e425d` (= main) |
|---|---:|---:|
| `cargo check -p rust-graph --features deep,parser` | 49s, 3 crates | 55s, 3 crates |
| `cargo test -p deep-grammars --no-run` | 57s, 4 crates | 33s, 5 crates |
| `cargo check` after touching one language file | 16s | 9s |

`main` is still the split tip, so (a) and (b) as named coincide and (a) is measured
at its parent `810461e5`. The split does not shorten a build - `rustc` recompiles
the whole crate whichever module changed - it buys one file per language to edit
and review, not compile parallelism.
