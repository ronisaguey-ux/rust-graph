
## OPEN — JS reader attaches calls to every enclosing symbol (found 2026-12-02, Gideon)

Repro (binary at HEAD, `--stdout --no-cache`):
```
mkdir -p /tmp/js2 && printf 'var a = 1;\n' > /tmp/js2/a.js && printf 'function g(){ h(); }\n' > /tmp/js2/b.js
rust-graph build /tmp/js2 --stdout --no-cache
```
Measured: `a.js:<module> calls=['js_eval','js_eval']` (a file with NO call at all),
`b.js:<module> calls=['g','h',...]` and `b.js:g calls=['h','g',...]` -> edges
`b.js:<module> -> b.js:g` AND a fabricated `b.js:g -> b.js:g`.

So (1) a call is registered in every scope that encloses the line, not only the
innermost, and (2) the symbol's own name lands in its call list as a self-call.
`tests/path_choice.rs` is NOT stale: it expects `calls deep=0` on `opaque.js` and
the reader emits them, which is why 3 of its 7 tests fail on this tree and on
18ee6a45a. Fix the reader, then the fixture passes without a re-pin.

Separately fixed 2026-12-02: reserved placeholder slots (`js_eval`, `d_eval`) are
never bound, so they can no longer produce edges; they still occupy their index so
event `["c",idx]` references stay valid.
