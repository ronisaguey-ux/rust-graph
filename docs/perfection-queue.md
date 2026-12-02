
## OPEN — a member call still lands twice: `["res.setHeader","setHeader"]` (found 2026-12-02, Gideon)

After the lane-1 fix (8172aa72f) a member call is bound only to the innermost
symbol, but it is still emitted twice inside that symbol: once as the member
path (`res.setHeader`) and once as the bare name (`setHeader`).
`tests/deep_facts.rs::deep_facts_a_member_call_from_the_corpus_is_one_path`
expects exactly `["res.setHeader"]` and fails on 65f467d65 and on 8172aa72f
(269 vs 271 passing — the lane fix closed two other corpus tests, so this is the
remaining half of the same defect). Fix: when a receiver is present, do not also
push the bare callee name.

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
