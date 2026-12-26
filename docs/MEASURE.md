# Measuring rust-graph

Every number in this repo comes from one of these commands. They are written to be
pasted as-is, in this order, and each one prints the only line that matters.

## 0. What counts as done

The official gates live in `docs/TARGETS.md` (owner-approved 2026-11-25, loosened
2026-12-19): LOC-weighted
fallback <= 2% per language, file-weighted <= 5% as a floor, corpus-wide LOC lost
<= 1%, no single FRCE class above 30% of what is left, FRCE unclassified < 3%.
A round is judged on those, not on the file number alone.

## 1. Build the binary the measurements use

```bash
export PATH=$HOME/.cargo/bin:$PATH \
       CARGO_TARGET_DIR=/home/roni/Roni_workspace/likely-junk/likely-junk/rg-kbuilds/verify \
       CARGO_BUILD_JOBS=6
cd /home/roni/Roni_workspace/projects/rust-graph/worktrees/rg-ultimate
cargo build --features "deep parser"
```

The binary lands at
`$CARGO_TARGET_DIR/x86_64-unknown-linux-musl/debug/rust-graph`.

Any `cargo test` run in the same target directory **overwrites** that binary
without the `deep` feature; the symptom is `unknown option --lexer`. Rebuild
before measuring. (The `event-split` feature was deleted on 2026-11-13: it never
beat the default on the measurement subset, so it is gone rather than dormant.)

## 2. Measure one corpus

```bash
python3 /tmp/shard_sweep.py /tmp/opencode/sweep-local/python \
        /tmp/sweep_python.json 8
```

`shard_sweep.py` links the corpus into N disjoint shards, runs
`rust-graph build <shard> --no-cache --stdout` on each, merges the `sources` rows
and writes the merged record plus a one-line total. The corpora are copied under
`/tmp/opencode/sweep-local/` (CPython 3.12 stdlib, a JS sample, a TS sample and
this workspace's Rust); they are not in the repo because they are 6,000 files of
other people's code.

| language | root | baseline |
| --- | --- | --- |
| javascript | `/tmp/opencode/sweep-local/js` | 691 / 1995 |
| typescript | `/tmp/opencode/sweep-local/ts` | 406 / 2000 |
| python | `/tmp/opencode/sweep-local/python` | 146 / 568 |
| rust | `/tmp/opencode/sweep-local/rust` | 345 / 1816 |

A record is the JSON `build --stdout` prints; the fields that matter are
`files`, `sources[].deep_fallback` and `deep.mode`.

Sweep with the harness in this repository, not a copy in `/tmp`, so the record it
writes outlives the box:

```bash
python3 tools/shard_sweep.py /tmp/opencode/sweep-local/js /tmp/js.json 6
```

It writes `/tmp/js.json` and `/tmp/js.json.reasons.json`. The second file is the
per-language reason histogram, and it exists because a single number hides a
trade: a phase that fixes twelve missing events and introduces twelve missing
symbols reports the same total as a phase that did nothing. Compare the two
histograms, not just the two totals:

```bash
python3 - <<'EOF'
import json
for phase in ("before", "after"):
    d = json.load(open(f"/tmp/{phase}.reasons.json"))["reasons"]
    print(phase, d)
EOF
```

## 3. Prove a delta is explained

```bash
python3 tools/diff.py /tmp/sweep_python.json /tmp/sweep_python_after.json
```

Exit 0 means every file that moved forward is accounted for. Exit 2 means a file
moved clean → fallback without a named reason: that is a regression and the
commit does not happen. `--by lang,reason` groups the delta; `--json` prints it.

The comparison is only meaningful between records of the same corpus and the same
binary features. A sweep made against a binary built for another feature set
compares to nothing.

## 4. The suites

```bash
cd /home/roni/Roni_workspace/projects/rust-graph/worktrees/rg-ultimate
cargo test --workspace --features "deep parser"     # 1463 tests
cd /home/roni/Roni_workspace/felicity
python3 -m pytest -q                                 # 1169 tests
```

Both must be green before a commit. `cargo test` in the measurement target
directory leaves a test binary in place of the measuring one — rebuild step 1
afterwards.

## 5. Inspect one file by hand

```bash
B=/home/roni/Roni_workspace/projects/rust-graph/repos/rust-graph
mkdir -p /tmp/one && cp <file> /tmp/one/
$B build /tmp/one --lexer --no-cache --stdout > /tmp/lexer.json
$B build /tmp/one --deep  --no-cache --stdout > /tmp/deep.json
```

`--lexer` is the one-pass reader, `--deep` is the CST only, `--compare` prints the
per-file difference without choosing. The record holds `symbols`, `edges`,
`imports`, `unresolved` and `flows`; `deep.mode` and `paths` say which reader
produced it.

## 5b. Conformance: coverage, recovery and time per file

The deep reader has its own harness, and it reports what the sweep cannot see:

```bash
D=/home/roni/Roni_workspace/likely-junk/likely-junk/rg-kbuilds/verify/x86_64-unknown-linux-musl/debug/rust-graph-deep-scan
$D conformance /tmp/opencode/sweep-local/ts          # one line per file, then per language
```

Each file line carries `nodes`, `kinds=seen/declared`, `errors` (the CST's own
recovery count, not a fallback) and the best of `--reps` parse times. The summary
line adds totals, the union of kinds across the corpus and how many files parsed
clean; the `language` lines give the same per grammar. Kinds seen against kinds
declared is the number that says whether a corpus exercises a grammar at all — a
grammar with 286 kinds and 252 seen is being read, one with 40 seen is not.

Baseline on the four corpora (2026-11-13): js 223/286 kinds and 1,978/2,000 clean
files, ts 252/286 and 1,960/2,000, python 176/178 and 500/568, rust 225/231 and
1,795/1,816. Python's 68 unclean files are the largest recovery share of any
corpus and the place to look after the fallback work in `PAIRING.md`.

## 5c. Both readers in one command

`auto` hides a regression in either path: the mix changes with the corpus, so a
slower CST can look like a faster run. `tools/bench_paths.py` runs the three
modes the binary already has over the same directory and prints time and peak
RSS for each, plus the guard's share (`auto - lexer - deep`):

```bash
tools/bench_paths.py                 # the four local corpora
tools/bench_paths.py /tmp/corpus     # any directory
```

Measured 2026-11-13, release build, `--no-cache`:

| corpus | lexer ms | deep ms | auto ms | guard ms | peak MB |
| --- | ---: | ---: | ---: | ---: | ---: |
| js (1995) | 3,771 | 7,202 | 14,976 | 4,003 | 62.1 |
| ts (2000) | 1,088 | 1,909 | 5,512 | 2,515 | 14.0 |
| python (568) | 1,613 | 2,797 | 14,410 | 10,000 | 9.2 |
| rust (1816) | 13,766 | 25,388 | 65,633 | 26,479 | 27.1 |

The guard is the end-to-end cost that matters and it is not evenly spread: 2 ms
per file on js and ts, 17 ms on python, 15 ms on rust — the two corpora whose
files carry the most events per symbol. That is where the next performance work
belongs; a faster parser would barely move `auto` on either.

## 6. Cost, batching and the cooling-off rule

A full sweep on a rented 80-core Vast box costs about **4 cents**: rent, run,
destroy. `tools/vast_sweep.sh` rents and runs the command after `--`, and
destroys the instance from an `EXIT/INT/TERM/HUP` trap, so a sweep that dies
mid-run (a compiler crash, a timeout, a kill) still destroys the box. The rule
is proven rather than assumed:

```bash
tools/vast_sweep.sh --self-test
# SELF-TEST OK: failed sweep still destroyed instance 12345
```

Spend it once per language, not once per fix. One call per language, its output
piped through `head`/`awk`/`jq` — a raw log or a full `ps` table in the
conversation is paid for again on every later step of that turn, which costs
more than the sweep did.

**Cooling-off rule.** A fix that flips one file and breaks two is reverted in
the same turn, and the reversal is committed — never left half-applied while the
next idea is tried. The measurement that shows the break is quoted in the commit
message so the next reader does not re-run the experiment.

## 7. Rolling a phase back

A phase is one commit (or a short chain). Undoing it is one command, and the
numbers that justified it are re-derived in the same breath:

```bash
git revert --no-edit <phase-commit>          # the commit, not the tree
git log --oneline -3                         # the revert is its own commit
tools/repro_build.sh --print                 # the binary is a new artifact now
# then the four sweeps and the gate, exactly as in section 2 and 3:
python3 /tmp/shard_sweep.py /tmp/opencode/sweep-local/js  /tmp/after_js.json 6
python3 /tmp/shard_sweep.py /tmp/opencode/sweep-local/ts  /tmp/after_ts.json 6
python3 /tmp/shard_sweep.py /tmp/opencode/sweep-local/python /tmp/after_python.json 6
python3 /tmp/shard_sweep.py /tmp/opencode/sweep-local/rust /tmp/after_rust.json 6
tools/diff.py <before>.json <after>.json     # refuses an unexplained regression
cargo test --workspace --features "deep parser"
(cd /home/roni/Roni_workspace/agents/live/bugbounty_agent && python3 -m pytest -q)
```

`git revert` never rewrites history, so a bad phase stays visible in the log as
the thing that was tried and withdrawn — which is the point: the next reader
learns from the reversal instead of digging for the missing code.

Do not `git reset --hard` a phase commit that has been pushed: the remote keeps
the commit and the local branch then lies about what the corpus was measured on.

## The guard's cost, and the 5% budget

Measured 2026-11-13 on the 1,995-file JavaScript corpus, release build, cold
cache, `RG_TIMING=1` (the binary then prints the nanoseconds it spent inside the
guard's comparison):

| run | wall | guard | share |
| --- | ---: | ---: | ---: |
| before any work | 27.4 s | 19.8 s | 72% |
| after the indexes and the line table | 14.8 s | 7.4 s | 50% |

So the guard got 2.7× faster and the build 1.85× faster, and the 5% budget is
still not met. It is worth saying plainly rather than tuning the definition: the
comparison is not 5% of this build, it is half of it.

What was fixed, in order of what it bought:

- **`src.lines().nth(n)` in every line-shaped check.** Each of the twenty-odd
  helpers scanned the file from its first byte to reach line `n`, and they run
  per event, so the guard was quadratic in file size for no reason at all. The
  source is now split once per file into a `Lines` table and lookups are
  constant time. This was the largest single win.
- **Deep calls indexed by leaf name and line.** The call check rescanned every
  deep call for every lexer call, allocating a `String` per comparison.
- **Event shapes cached per CST symbol.** A module symbol's pool is every other
  symbol's events, so the same value string was parsed once per enclosing
  comparison.

What is left is the shape derivation itself — `shape_at` walking each value and
`strip_literal_prefixes` looking at the statement's neighbourhood — which is
linear work the comparison needs for every event on both sides. Reaching 5% from
here means not deriving most shapes, not deriving them faster: a cheap
pre-screen that can prove agreement without shaping, or comparing lazily until
the first real difference. Both change the guard's design, so they belong to a
decision about the budget rather than to a tuning pass.

Instrumentation: `RG_TIMING=1` prints the guard total, `RG_PHASE=1` breaks it
into imports, symbol names, calls, the event comparison, and inside that the
wanted rows, the found rows, and the pairing. Both are environment-gated and
cost one environment lookup per file when off.

## 5d. The parse target: under 3 ms per file, on the rust corpus

The phase-5 performance condition is a per-file parse time, so it is measured on
the parser alone, not on the record: `rust-graph-deep-scan conformance` reads
each file and reports the best of `--reps` passes, with no facts extraction and
no guard in the number.

```sh
python3 tools/parse_perf.py            # measure
python3 tools/parse_perf.py --check    # fail over 3 ms p95, or over the pin
```

Measured 2026-11-15, release build, rust corpus 1,816 files, best of 5:

| mean | p50 | p95 | p99 | max |
| ---: | ---: | ---: | ---: | ---: |
| 0.57 ms | 0.28 ms | **1.67 ms** | 5.33 ms | 23.25 ms |

The largest file is reported separately because one corpus p95 says nothing
about the file five times bigger than the rest: `001161_exec_engine.rs`,
765,691 bytes and 197,780 nodes, parses in 23.2 ms. Three milliseconds is a
per-file budget at this corpus's node counts, not a budget any 765 kB file can
meet — 255 MB/s through a CST that builds 197,780 nodes is not a target, it is a
different design.

Best of five is the measurement, not one pass: this machine runs a fleet of
agents and a single pass measures the scheduler as much as the parser (one pass
on the same binary, same corpus, gave a p95 anywhere from 1.5 ms to 5.8 ms).
`tools/parse_perf.py --record` pins the numbers; `--check` fails on a 25%
regression, which is the size of a real slowdown rather than of that noise.

### Per language, not just Rust

`tools/parse_perf.py --by-lang` prices every language the conformance pass
detects in one sweep, because each row names the language it parsed. The phase-6
budget is the same 3 ms per file at p95, applied per language rather than to the
whole sweep: a language whose p95 sits over the line is a parser problem wearing
a corpus as a disguise, and averaging it against a fast language hides it.

```sh
python3 tools/parse_perf.py --by-lang --reps 1 --corpus /tmp/opencode/sweep-local
python3 tools/parse_perf.py --by-lang --check      # 3 ms p95, or 25% over the pin
python3 tools/parse_perf.py --by-lang --docs       # rewrites docs/parse-budgets.md
```

Measured 2026-11-17 at `0f638f5` over the local sweep root (65,000 files): the
worst per-language p95 is C++ at 2.32 ms, and every other language is under
1.7 ms. `--check` gates a language with fewer than 20 files out of the pass:
five files have no p95 worth failing a phase on.

## LOC-weighted fallback (added 2026-11-24)

A file-weighted percentage treats a 40-line fixture like a 3,000-line module, and the
43-language corpora are dominated by small files: median 9 non-blank lines in awk, 101 in
powershell, 125 in tcl. Two numbers are now reported together, never one alone:

- **file %** — files with at least one `loss` row / files in the corpus (what every earlier
  round reported).
- **LOC %** — non-blank lines inside those files / non-blank lines in the corpus, i.e. the
  share of the *code* that still falls back.

`tools/loc_weighted.py` produces both from one run, plus the median and p90 file size, so a
corpus that is skewed small is visible in its own output. `tools/large_files.py` builds the
counterweight: for every language, real files of 700+ non-blank lines harvested from the
local tree, deduplicated by sha256, under `/tmp/opencode/lean/corpus45-large/<lang>/`, with a
manifest. Each lane measures its three languages on the normal corpus and on the large-file
corpus before the first attempt, and reports `file % / LOC %` for both.

Note: `loss` rows print paths **relative to the corpus root**, so any consumer must join them
to the root it passed in — matching on the raw path yields 0% LOC every time.
