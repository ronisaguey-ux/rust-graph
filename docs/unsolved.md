# Unsolved — the log of questions that outlived the work that asked them

This file is the record of a question the corpus asked and the code answered with
a measurement, not with an opinion. A question that is closed keeps its numbers;
a question still open says where the disagreement is counted
(`docs/RUST_CONSTRUCTS.md`) and which module owns it. `docs/PAIRING.md` is the
design behind the guard; this is the history of the shapes that shaped it.

Current state, 2026-11-17: js 0 fallbacks of 1,854 files, ts 2 of 2,000, python
0 of 568, rust 3 of 1,816, measured on the release binary by
`tools/phase4_gate.py` (see `docs/MEASURE.md`). The construct record and the
gate pins carry that same sweep, so `phase4_gate.py` and
`construct_report.py --check` both exit 0 at these numbers. What is left, and
why none of it is a reader fix a single lane should take, is in
`docs/fable-handoff.md`.

## Match arms: a block that belongs to the arm — **closed 2026-11-15**

**The question.** A Rust `match` arm has two readings: the arm's block is a
statement list of its own, or the whole arm is one expression that becomes its
own frame (a function-like node whose body holds the statements). The two readers
disagreed because the CST wrote one and the lexer the other, and nothing said
which was right.

**The reproduction.** `/tmp/r034/000035_line_boundary.rs`, reduced to four lines:
the CST wrote `m c` and `LPAREN` against a lexer row carrying only the call on
the next line. One arm, one block, two readers, one line apart.

**The reading that lost, with its number.** Arms as their own functions: rust
345 → **417** fallbacks. `tools/baselines/arm_merge.json` is the record of the
attempt that followed, and of why it was reverted.

**The reading that won.** The arm body merges its statements on the arm's first
line, exactly as the lexer writes them. The change lives in statement
finalisation and is reached only for Rust's `=>`, so it cannot move the other
three corpora — which is the shape of a fix that is attributable to one change
rather than a bundle.

**Measured, on the full corpus, before it was believed** (`tools/phase4_gate.py
--json`, commit `8412e5a`): rust **308** fallbacks of 1,816 files, js 136, ts 91,
python 14. The arm change was 37 under the 345 the plan allowed at the time.

**What remains of it.** The two readers still stamp different lines for a match
that is an assignment's value versus one that ends a block — the CST folds the
arm block into the `match_expression` value and the lexer only sees the head. The
fold is load-bearing there and dropping it cost seven rust files, so it stays and
the disagreement is documented where it can be read: `docs/PAIRING.md`, "Match
arms: one expression, and the fold that is load-bearing".

**Landed alone, on purpose.** The change is one commit touching one file
(`aa4c019`, `src/deep_facts/rust.rs`, 8 lines added and 2 removed), so a
regression after it is attributable to it and not to a bundle it travelled in.
That is checked rather than promised: `python3 tools/commit_audit.py --check`
reads the history and refuses a pinned merge fix that touched a test, a baseline
or a document, that grew past 40 lines, or that was measured by a commit without
it in history (`tools/baselines/merge_fix.json` holds the pin).

**Closed by** the statement-finalisation change and five coverage rows in
`tests/rust_coverage.rs` ("match arms: block body, guard, call value and
wildcard", plus the guard, or-pattern, binding-at and range-pattern rows from
P5-10).

## A call through `?` or `.await` keeps its receiver — **closed 2026-11-15**

**The question.** `self.server_handle.await.unwrap()` and `file?.as_str()?` put a
postfix operator between the value and the member. Both readers see the call;
they disagree on what the call is *named*. The lexer wrote the receiver's path
(`self.server_handle.unwrap`, `file.as_str`), the CST wrote a path that starts
with a dot (`.unwrap`, `.as_str`) because `path_of` did not look through
`try_expression` and `await_expression` — the two nodes Rust's grammar builds for
`?` and `.await`. A leading dot is the record's spelling for a call with no
name, so the guard read the whole call as one the CST never wrote.

**The reproduction.** Four lines, `/tmp/rgrepro1/a.rs`:

```rust
fn f(x: Option<String>) -> Option<&str> {
    let y = x?.as_str()?;
    Some(y)
}
```

The lexer wrote `c(n:x;[])`, the CST `n:x`: `?` is not a value, so whoever reads
the chain must keep the name on either side of it.

**The reading that lost, with its number.** Leaving the two postfix operators
opaque: rust **48** files and 51 losses of 1,816. The class is wider than the
`?` shape — the same hole lost `.await` receivers, and it is the same arm in
`path_of` that TypeScript's `!` already had.

**The reading that won.** `path_of` unwraps `try_expression` and
`await_expression` the way it already unwraps `parenthesized_expression` and
`non_null_expression`: a postfix operator does not rename the value it is applied
to, so the chain keeps its receiver. One arm in `src/deep_facts/go.rs`; the two
node kinds only Rust's grammar builds, so no other language's path can reach it.

**Measured, on the four corpora, before and after** (`tools/loss_count.py`,
release/musl binary):

| corpus | before | after |
| --- | ---: | ---: |
| js | 5 / 1854 (7 losses) | 5 / 1854 (7) |
| ts | 36 / 2000 (19) | 36 / 2000 (19) |
| python | 8 / 568 (8) | 8 / 568 (8) |
| rust | 48 / 1816 (51) | **36 / 1816 (39)** |

**Closed by** the `path_of` arm above, in the commit that carries this section
(`fix(rust): a ? or .await keeps its receiver`). No test pinned the leading-dot
spelling the CST used to write, so nothing had to be re-pinned for it; the
existing `tests/deep_facts.rs` rows still pass.

**Half of it, on one side only.** `path_of` is the CST. The lexer half of `.await`
was still open when this section was written: the `?` arm of the chain already
skipped its operator, but `.await` was consumed as a *segment*, so the same call
reached the record as `self.server_handle.await.unwrap` on one side of the guard
and `self.server_handle.unwrap` on the other. The `?` shape was answered here;
the `.await` shape only closed on 2026-11-16, in `src/expr.rs` (see "`.await` is
a postfix operator, not a member" below).

## A trait object names its own types — **closed 2026-11-15**

**The question.** `&dyn Fn(ElId, ElId) -> Vec<ElId>` is a type, and a type in a
closure's parameter list reaches both readers as part of the closure's value.
The lexer wrote every name in it — `Fn`, `ElId`, `Vec` — and the CST wrote only
`dyn`: `function_trait`, the node the grammar builds for `Fn(…) -> T`, had no
form, so it formed as the constant and the names inside it left the record. The
file was then blamed for names the CST had dropped.

**The reproduction.** One line, `/tmp/rgrepro1/a.rs`:

```rust
fn f() {
    let stacked = |under: &dyn Fn(ElId, ElId) -> Vec<ElId>| { d() };
}
```

The lexer wrote `m:[n:under,n:dyn,n:Fn.Vec,n:ElId]`, the CST
`m:[n:under,m:[n:dyn]]`.

**The reading that lost, with its number.** Leaving `function_trait` unread:
rust **36** files and 39 losses of 1,816, six of them closures whose parameter is
a `dyn Fn`.

**The reading that won.** A `function_trait` forms as the merge of its children,
the same shape `dynamic_type` already gives its bounds. One arm in
`src/deep_facts/rust.rs`; the node is only ever built by Rust's type grammar, so
no other language can reach it.

**Measured, on the four corpora, before and after** (`tools/loss_count.py`,
release/musl binary):

| corpus | before | after |
| --- | ---: | ---: |
| js | 5 / 1854 (7 losses) | 5 / 1854 (7) |
| ts | 36 / 2000 (19) | 36 / 2000 (19) |
| python | 8 / 568 (8) | 8 / 568 (8) |
| rust | 36 / 1816 (39) | **28 / 1816 (31)** |

**Closed by** the `function_trait` arm, in the commit that carries this section.
The argument list of the trait (`Fn(ElId, ElId)`) still forms as the constant, so
a name that appears *only* in the argument list is not yet in the record; nothing
in the corpus asks for it, and saying so here is cheaper than guessing.

## A function type is not a call — **closed 2026-11-15**

**The question.** `pick: fn(&Corners) -> f64` is a function *type* in a closure's
parameter list. The lexer read the group as a call — `fn` as the callee, `Corners`
as its argument — and then read the `->` as a member separator, so `f64` arrived
as a *name of the value*. The CST wrote the parameter's type name and nothing
else, and the file was blamed for a call and a name the source never makes.

**The reproduction.** `/tmp/rgrepro1/a.rs`, four lines:

```rust
fn f() {
    let corner = |prop: &str, pick: fn(&Corners) -> f64| {
        prop.len()
    };
}
```

The lexer wrote `t:[m:[n:prop,n:str],m:[n:pick,c(0;[n:Corners])]]`, the CST
`m:[n:prop,n:str,n:pick,n:Corners]`.

**The reading that lost, with its number.** `fn` as a callee: rust **28** files
and 31 losses of 1,816. `rust_type_group` excused `dyn Fn(..)` and `impl Fn(..)`
by the word two tokens before the group; for `fn(..)` the keyword is the token
*in front* of it, so the same reading was never applied.

**The reading that won.** `fn` followed by `(` opens a type in the value reader:
the parameter list is consumed and the `-> T` after it is consumed as a type,
with the two words written to the record only when they are names — which they
are not. One branch in `src/expr.rs`, reached only for Rust's `fn`.

**Measured, on the four corpora, before and after** (`tools/loss_count.py`,
release/musl binary):

| corpus | before | after |
| --- | ---: | ---: |
| js | 5 / 1854 (7 losses) | 5 / 1854 (7) |
| ts | 36 / 2000 (19) | 36 / 2000 (19) |
| python | 8 / 568 (8) | 8 / 568 (8) |
| rust | 28 / 1816 (31) | **27 / 1816 (30)** |

**Closed by** the `fn` branch, in the commit that carries this section. It clears
one file: the `fn`-typed parameter is rare in the corpus, and the six closures
whose parameter is a `dyn Fn(..)` were cleared by the `function_trait` arm above.

## A name has one spelling inside a macro too — **closed 2026-11-15**

**The question.** A closure parameter named `this` — legal Rust, since `this` is
not a keyword — is spelled `self` by the record: the one-pass reader renames any
`this` to `self`, and so does the CST's `path_of`. Inside a macro's argument list
the CST kept the source's spelling instead, so `this.accent(…)` reached the
record as `this` while the same closure's parameter reached it as `self`.

**The reproduction.** `/tmp/rgrepro1/a.rs`:

```rust
fn f() {
    let render = |this: &Prompt| {
        let a = format!("{} {}", this.accent("x"), this.bold(m));
        a
    };
}
```

The lexer wrote `m:[n:format,t:[0,c(n:self;[0]),c(n:self;[n:m])]]`, the CST
`m:[n:format,m:[0,c(n:this;[0]),c(n:this;[n:m])]]`.

**The reading that lost, with its number.** The token-tree path builder as the one
place that keeps the source's spelling: rust **27** files and 30 losses of 1,816,
three of them in the one file that names a closure parameter `this`.

**The reading that won.** A token-tree path is spelled like every other path in
the same reader: `rust_tt_path` writes `self` for the word `this`, the way
`path_of` and the shared form arm already do. One branch in
`src/deep_facts/rust.rs`.

**Measured, on the four corpora, before and after** (`tools/loss_count.py`,
release/musl binary):

| corpus | before | after |
| --- | ---: | ---: |
| js | 5 / 1854 (7 losses) | 5 / 1854 (7) |
| ts | 36 / 2000 (19) | 36 / 2000 (19) |
| python | 8 / 568 (8) | 8 / 568 (8) |
| rust | 27 / 1816 (30) | **26 / 1816 (27)** |

**Closed by** the `rust_tt_path` spelling, in the commit that carries this
section. Two spellings of one name cannot be told apart from two names, so the
rename belongs in the reader that renames, not in the guard.

## A turbofish closes where its angle brackets do — **closed 2026-11-16**

**The question.** `f(a, None::<Vec<Entry<T>>>, g(b))`. A turbofish names a type,
not a value, so the value reader skips it. The tokenizer reads `>>` as one
operator, and the skip counted only a lone `>`, so the list never closed and the
skip ran to the end of the statement — every later argument and call went with
it. `f::<<T as Tr>::Out>` is the same hole pointing the other way: one token opens
two lists.

**Measured** (`tools/loss_count.py`, release/musl binary): rust 23 / 1,816 files
(24 losses) → **22 / 1,816 (23)**. js 2 / 1854 (4) and ts 34 / 2000 (19) did not
move.

**Closed by** `d4242ab`, one block in `src/expr.rs`: the skip is a depth counter
that reads `<<` as two openers and `>>` as two closers, and a turbofish stamps its
call on the line of its `::` when the parenthesis is written further down.

## `.await` is a postfix operator, not a member — **closed 2026-11-16**

**The question.** `start.await.status`. The chain keeps its receiver across `?`
(see above), but `.await` was still consumed as a *segment*, so the lexer named
`start.await.status` where the CST, reading through an `await_expression`, names
`start.status`. A member the source never writes is a name the guard blames on
the wrong reader.

**Measured**: rust 22 / 1,816 (23 losses) → **21 / 1,816 (22)**. js and ts
unchanged.

**Closed by** `6d4fcc7`, `src/expr.rs`: `.await` is skipped beside `?` for Rust
only, and no segment is pushed for it.

## An awaited target is not named `.await.inner` — **closed 2026-11-16**

**The question.** `self.rcvs.lock().await.inner = ..`. The target reader
(`target_path`, `src/parser.rs`) joined every token it walked, so the *place*
being assigned was spelled `.await.inner` — a path the CST never writes, since the
CST names the target `.inner` through its `await_expression`.

**Measured**: rust 21 / 1,816 (22 losses) → **20 / 1,816 (21)**. js and ts
unchanged.

**Closed by** `1535e3c`, `src/parser.rs`: the target walk steps over `.await` the
way it already steps over a subscript.

## A let condition is stamped where it starts — **closed 2026-11-16**

**The question.** `if let Some(x) =` followed by a value whose first token is
several lines down. The condition event was stamped on the value's first token,
while the CST stamps its `let_condition` on the `let`; one condition became two
events, one line apart, that no line could pair.

**Measured**: rust 20 / 1,816 (21 losses) → **18 / 1,816 (19)**. js and ts
unchanged.

**Closed by** `87b7722`, `src/parser.rs`: `expression_event_at` takes the line its
caller names, and a stripped let condition is stamped on its `if`/`while` token.
`expression_event` keeps the old spelling for every other caller.

## A brace inside a let pattern is not the body — **closed 2026-11-16**

**The question.** `if let Self::Enabled {` newline `core,` newline `..` newline
`} = self`. That brace lists the fields of a pattern; opened as the body, the
fields became statements of their own and the condition lost its value to the
line below them. A `let` in a condition is followed by a pattern until its
binding `=`.

**Measured**: rust 18 / 1,816 (19 losses) → **16 / 1,816 (15)**. js and ts
unchanged.

**Closed by** `4e5cd32`, `src/parser.rs`: `rust_let_pattern_open` answers whether
the statement so far ends inside a condition's pattern (from the last `let` that
follows `if`/`while`/`&&`/`||` to a top-level `=`), and `if`/`while`/`else` brace
openers consult it before taking the brace as a body.

## Applying a constructed value is an anonymous call — **closed 2026-11-16**

**The question.** `CFUNCTYPE(c_void_p, c_size_t)(addr)`. The value the
constructor built is then applied, and an application has no name — exactly like
`f(x)(y)`. The reader glued the class to the call anyway, so the record named
`CFUNCTYPE().call`, a method no source spells and one the resolver would tie to
any method named `call`.

**Measured**: python 8 / 568 (8 losses) → **7 / 568 (7)**; rust stayed at
16 / 1,816 (15), js and ts unchanged.

**Closed by** `0c1a926`, `src/expr.rs`: when the callee path is empty the class
that built the value is not glued to the target. A member called on that same
value still carries its class (`Repo(db).find` stays `Repo().find`).

## Still open

The codes, counts and owning modules are regenerated into
`docs/RUST_CONSTRUCTS.md` and `docs/READERS.md` from
`tools/baselines/constructs.json`; this file does not repeat them, so it cannot
go stale beside them. The open questions behind those codes are, in the order
they cost the most rust files (rust rows of the 3 fallbacks measured 2026-11-17,
in parentheses; a question with no live rust row keeps the row count it had):

1. **The CST has no node for a call the lexer read**
   (`CST_MISSING_KIND:call`, 2 rows): a grammar gap, so `src/deep/` and the
   grammar tables, not the guard. Both rows are the same file twice over: the
   source repeats a `fn` header line, so the whole block is in recovery and the
   call inside it has no node to be read from.
2. **Two events on one line that cannot be paired** (`PAIR_AMBIGUOUS:1`, no rust
   row today, one ts row): the classifier decides the file; the readers have to
   agree first.
3. **The lexer invents a name the CST never writes** (`LEX_OVER_EMIT:name`, 1
   rust row and 1 ts row): the value reader's merges. The fix belongs in
   `src/expr.rs`, where both readers' value shapes are decided for every
   language. The rust row is a `match` keyword inside a `json!` token tree; the
   ts row is an object literal the CST read as four empty parts.
4. **Grammar recovery over budget** (`CST_DEGRADED:recovery`, no rust row
   today): error nodes are the CVD parser's recovery, not a reader
   disagreement, and the threshold is the only knob that is honest here.
5. **The lexer invents a callee** (`LEX_OVER_EMIT:call`, no rust row today):
   call detection in the same reader; a pattern, a type or a range read as a
   call.
6. **The two readers disagree about a call's targets**
   (`CST_SHAPE_MISMATCH:targets`, no rust row today): the bucket is named when
   the reason reads "target list differs" (`reason_code` in `src/pipeline.rs`),
   and it is a reader/guard agreement, not a grammar gap — the CST writes one
   target list, the lexer another, and neither is wrong on its own.
7. **The CST has no node for a symbol the lexer read**
   (`CST_MISSING_KIND:symbol`, no rust row today): the generic "the CST lost a
   symbol" reason, so the owning module is the language's table and walk arm
   (`src/deep_facts/<lang>.rs` and its `src/deep/` kinds), never the guard.

Entries 6 and 7 were missing from this list while the corpora paid for them:
they are the two codes that `reason_code` produces with no question written
here, which P8-08 cannot close until each fallback is attributed. Neither costs a
rust file any more — the rust corpus moved under them while the C and Go tables
below kept them near the top, which is the reason the rust order above is not the
order the C family pays in.

This list is ordered by **rust** cost, and the C family does not pay in that
order. Measured 2026-11-16 with both readers forced on (C 554 fallbacks of
1,849 files, Go 5,828 of 12,004). Re-measured 2026-11-17 through
`tools/auto_audit.py --lang c|go`, which sets `RG_AUDIT=1` itself — no worktree,
no `lang_for` flip: C 295 of 2,010 files (544 losses, 137 of them
`CST_DEGRADED:recovery`), Go 7,015 of 15,612 (12,133 losses). The two sweeps are
different corpus builds, so the counts are not comparable with each other; the
table below is the 2026-11-16 one.

| files | code | C | Go |
|---:|---|---:|---:|
| 1610 | `CST_MISSING_KIND:call` | 195 | 1415 |
| 1030 | `LEX_OVER_EMIT:name` | 71 | 959 |
| 950 | `CST_MISSING_KIND:symbol` | 9 | 941 |
| 879 | `LEX_OVER_EMIT:call` | 21 | 858 |
| 833 | `CST_SHAPE_MISMATCH:targets` | 5 | 828 |
| 688 | `PAIR_AMBIGUOUS:1` | 60 | 628 |
| 174 | `CST_DEGRADED:recovery` | 128 | 46 |
| 73 | `CST_MISSING_KIND:constant` | 51 | 22 |

`CST_DEGRADED:recovery` is 128 of C's 554 in that sweep, and 137 of the 295
measured on 2026-11-17 — grammar recovery, not a reader disagreement, and no
current target covers it. Reading the table in rust order would spend the next
pass on the wrong two codes.

## 2026-11-23 — Neon pass: 15 Kinds tables, member/scope paths, and targeted reader fixes

Measured on `corpus45` with `RG_AUDIT=1 RG_LOSSES=1` (`x86_64-unknown-linux-musl`, `--features "deep parser"`, `--no-cache`):

- **15 empty-table languages wired in `src/deep_facts/mod.rs`**: Dart, Haskell, Solidity, Ruby, PHP, Lua, Crystal, F#, Tcl, R, PowerShell, Zig, Awk, Pascal, and Shell/Bash gained `Kinds` tables (`definitions`, `calls`, `imports`) and statement-level `enter` arms, paired with unified `generic_path_import`, `hs_import`, and `lua_local_declaration` in `src/deep_facts/go.rs`.
- **Shared `member`/`scope` path resolution (`src/deep_facts/go.rs`)**: added `constant`, `name`, `variable_name`, `self`, `parent` leaves and `member`, `safe_member`, `scope`, `member_access_expression`, `scoped_property_access_expression` to `path_of`, `form`, `member_name`, and `assignment_targets` — dropping call/event losses simultaneously across Crystal, Solidity, PHP, Ruby, Lua, and R.
- **Targeted fixes**: Java `for_header` (classic `variable_declarator` + enhanced-for `for (E e : iter)`), F# `#if`/`#nowarn` preprocessor comments (`batch_f/fsharp.rs`) and `open` modifier skip (`src/parser.rs`), PHP closure `use (...)` (`src/parser.rs`), Shell non-assignment arguments (`src/parser.rs`), C/C++/ObjC goto labels (`src/parser.rs`), Java `my`/`local`/`our`/`let` noise skip (`src/expr.rs`), Crystal `lib`/`fun`/`alias`, Solidity `pragma`/`mapping`/`returns`/`state_variable`, Awk `BEGIN`/`END`/`print`/`pattern_rule`, Zig `var_declaration`/`builtin_call`.
- **Reverted per gate rule**:
  1. `in_command_call` guard in `src/expr.rs` (`juxtaposed`): raised Tcl `684 -> 817` files; reverted.
  2. `mapping_body` named-parameter rule in `crates/deep-grammars/src/batch_d/solidity.rs`: raised Solidity `159 -> 165` files; reverted.

| language | before (files/rows) | after (files/rows) | delta files | status |
|---|---:|---:|---:|---|
| java | 177 / 243 | 93 / 142 | -84 | PASS (<120) |
| fsharp | 134 / 134 | 114 / 114 | -20 | PASS (<120) |
| crystal | 212 / 213 | 118 / 141 | -94 | PASS (<120) |
| dart | 1278 / 1278 | 694 / 1248 | -584 | open |
| php | 1258 / 1636 | 718 / 4525 | -540 | open |
| awk | 488 / 1087 | 308 / 1049 | -180 | open |
| ruby | 1566 / 1603 | 1408 / 3320 | -158 | open |
| pascal | 829 / 8075 | 779 / 8075 | -50 | open |
| bash | 476 / 1010 | 436 / 468 | -40 | open |
| solidity | 178 / 178 | 142 / 202 | -36 | open |
| r | 656 / 664 | 622 / 7194 | -34 | open |
| haskell | 519 / 520 | 507 / 508 | -12 | open |
| zig | 205 / 1182 | 198 / 918 | -7 | open |
| powershell | 266 / 267 | 262 / 263 | -4 | open |

Cross-language regression check on the 4 original corpora: **0 movement** (`python` 23/25, `javascript` 23/23, `typescript` 28/36, `rust` 26/27). Self-parse of `rust-graph/src`: **0 fallbacks**.

### Round 2 additions (2026-11-23)

- **Brace-context detector (`src/parser.rs`)**: added `BraceContext` (`Block | StructLiteral | TableConstructor`) behind a fast-path token check with unit test `brace_context_keeps_braced_initialiser_one_statement` (`256 passed, 0 failed`). Measured on full `corpus45/go`: `436/806 -> 432/514` (`-4` files, `-292` rows).
- **Ruby (`src/deep_facts/go.rs`)**: direct-child argument collection (including `label_argument` and `simple_symbol`) for paren-less `call`/`command_call` -> `1408/3320 -> 1401/3183` (`-7` files, `-137` rows).
- **Lua (`src/deep_facts/go.rs`)**: `table_constructor` (`named_field`, `keyed_field`) + `local_declaration` assignment event emission -> `569/1083 -> 559/837` (`-10` files, `-246` rows).
- **Objective-C (`src/deep_facts/c_family.rs`)**: allow whitespace between `#` and `include`/`import` in `c_includes` -> `265/376 -> 246/358` (`-19` files, `-18` rows, `import` losses `29 -> 0`).
- **C# (`src/lexer.rs`)**: consume C# 11 `u8`/`U8` UTF-8 string literal suffix -> `532/848 -> 529/869` (`-3` files, `call` losses `128 -> 98`).
- **Erlang (`src/parser.rs`)**: recognize single-quoted atom function heads (`'name'(Args) ->`) -> `1268/1357 -> 1266/1355` (`-2` files, `-2` rows).
- **Solidity (`src/deep_facts/mod.rs`)**: `using_directive` / `event_definition` / `error_definition` statement emission -> `142/202 -> 141/189` (`-1` file, `-13` rows).
- **Tcl (`src/deep_facts/mod.rs`)**: bare word/subcommand emission on `call_command` -> `684/684 -> 684/743` (`call` `681 -> 676`, zero crashes).
- **Self-parse & regression**: `rust-graph/src` `0` losses; 4 original corpora (`python` 23/25, `javascript` 23/23, `typescript` 28/36, `rust` 26/27) unchanged.

### Round 3 additions (2026-11-23)

- **Ruby (`src/deep_facts/mod.rs`, `src/deep_facts/go.rs`)**: fixed `command_call` unwrapping (`form(id)` directly instead of `expression_statement(id)`) and emitted `["n","true"|"false"|"nil"]` for Ruby/Crystal boolean/nil literals -> `1401/3183 -> 1301/2263` (`-100` files, `-920` rows).
- **Multi-language `call_arguments` (`src/deep_facts/go.rs`)**: added `"call_arguments"` to `call_form_link` (excluding `ZIG`/`R` where argument wrappers inflated rows):
  - Awk `308/1049 -> 284/883` (`-24` files, `-166` rows)
    - **Since 2026-12-28**: the passes over the text of an Awk file are gone. It is cut into tokens by `crates/deep-grammars/src/batch_d/awk_scan.rs` and `awk_tokens.rs`, and read by `src/parser/awk.rs` and `src/deep_facts/awk.rs` into one tree. The state is in `docs/awk-remaining-classes.md`.
  - Erlang `1266/1355 -> 1242/1330` (`-24` files, `-25` rows)
  - Lua `559/837 -> 551/795` (`-8` files, `-42` rows)
  - Solidity `141/189 -> 139/184` (`-2` files, `-5` rows, including `struct_field`)
  - Pascal `779/8075 -> 778/8056` (`-1` file, `-19` rows)
- **PHP (`src/deep_facts/mod.rs`)**: added `property_declaration`, `const_declaration`, and `namespace_declaration` event emission -> `718/4525 -> 675/1330` (`-43` files, `-3,195` rows).
- **Dart (`src/deep_facts/mod.rs`)**: added `library_directive`, `part_directive`, and `export_directive` event emission -> `694/1248 -> 668/1081` (`-26` files, `-167` rows).
- **Reverted per row-regression rule**: Tcl Round 2 multi-word emission (`684/743 -> 684/684`), Bash/PowerShell `-flag` guard (`468 -> 4914` rows / `263 -> 305` rows), R generic `call_arguments` (`7194 -> 8636` rows), and Zig `test_declaration`/`builtin_call` form.
- **7-corpus regression guard**: `javascript` 23/23, `typescript` 28/36, `python` 23/25, `rust` 26/27, `kotlin` 84/90, `scala` 82/112, `swift` 68/90 (0 regressions). `rust-graph/src`: `0` losses. Unit tests: `256 passed, 0 failed, 24 ignored`.

## Round 4 Fallback-Reduction Progress (2026-11-23)

- **ruby**: `1301 files / 2263 rows` -> `1143 files / 1485 rows` (`-158 files / -778 rows`, 25 attempts)
- **erlang**: `1242 files / 1330 rows` -> `741 files / 893 rows` (`-501 files / -437 rows`, 25 attempts)
- **pascal**: `778 files / 8056 rows` -> `525 files / 2860 rows` (`-253 files / -5196 rows`, 8 attempts; resume at pascal attempt 9)
- **7-corpus guard**: `js 23/23`, `ts 28/36`, `py 23/25`, `rs 26/27`, `kt 84/90`, `sc 82/112`, `sw 68/90` (7/7 PASS); `rust-graph/src` self-parse `0/0`; `cargo test` `256 passed, 0 failed, 24 ignored`.

## Round 5 Fallback-Reduction Progress (2026-11-23)

- **pascal** (attempts 9–25, 25/25 complete): `525 files / 2860 rows` -> `350 files / 667 rows` (`-175 files / -2,193 rows`; cumulative R4+R5: `778/8056 -> 350/667`, `-428/-7389`)
- **php** (9 attempts, **PASSED <120**): `675 files / 1330 rows` -> `100 files / 332 rows` (`-575 files / -998 rows`; 29/43 languages under 120)
- **dart** (14/25 attempts; resume at dart attempt 15): `668 files / 1081 rows` -> `334 files / 500 rows` (`-334 files / -581 rows`)
- **7-corpus guard**: `js 23/23`, `ts 28/36`, `py 23/25`, `rs 26/27`, `kt 84/90`, `sc 82/112`, `sw 68/90` (7/7 PASS); `rust-graph/src` self-parse `0/0`; `cargo test` `256 passed, 0 failed, 24 ignored`.

## Lane 3 (`lane/carbon3`) Guard & Reader Closures (2026-11-29)

- **Guard O(1) line indexing + active-line pre-screen (`src/pipeline.rs`, `docs/MEASURE.md` 5% budget — closed 2026-11-29, commit `4903e388a`)**:
  - Replaced all 7 remaining `src.lines().nth(...)` / `skip(...)` linear scans (`is_visibility_call`, `is_attribute_call`, `is_tail_expression_line`, `is_method_declaration_line`, `is_member_signature_line`, and twice in `covers_value`) with O(1) `Lines::get` and `&src.rows[...]` slice indexing; pre-screened deep event shaping to `±1` line of lexer `a`/`r`/`x` events (`active_lines` / `want_near`); removed the unreachable `same_tag` full-file scan in `uncovered`; and added a `HashSet<&str>` fast path in `covers_value` when `found.len() > 32`.
  - **Single-file reproducers**: `a8205b36-commit.rs` `5,662 ms -> 726 ms` (`guard: 4.789s -> 0.396s`, `12.1x` faster, `0` fallbacks); `b6966bfc-CaseMapping.hs` `TIMEOUT (>30s) -> 21,391 ms` (`0` fallbacks).
  - **`/tmp/opencode/lean/corpus45` (`measure4.py` + `tools/loc_weighted.py`)**: `haskell` `TIMEOUT (exit=124) -> files=6 (exit=0)`; regression corpora unchanged (`fortran` `23/2214` = `1.04%` file%, `1.21%` LOC%; `perl` `3/192` = `1.56%` file%, `7.86%` LOC%; `objective-c` `10/636` = `1.57%` file%, `1.74%` LOC%).
  - **`/tmp/opencode/lean/corpus45-large` (700+ LOC)**: `haskell` `TIMEOUT -> files=0`, `objective-c` `TIMEOUT -> files=2` (`2/99` = `2.02%` file%, `2.03%` LOC%), `rust` `TIMEOUT -> files=40` (`40/531` = `7.53%` file%, `3.72%` LOC%), `pascal` `TIMEOUT -> files=59` (`59/799` = `7.38%` file%, `4.67%` LOC%), `swift` `TIMEOUT -> files=2`; `scala=0`, `awk=0`, `php=0`, `powershell=3`, `crystal=4`, `solidity=5` unchanged.
- **Pascal semicolon control statements v2 (`src/deep_facts/lane3.rs`, `src/deep_facts/mod.rs` — commit `7081f3ec1`)**:
  - Reads bracket/paren calls, single-line string escapes, `^=` compound assignments, and `self` receiver chains inside semicolon-delimited Pascal `if`/`else`/`while`/`with`/`for` control statements.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/pascal` `68 -> 59` files (`-9` files, `59/799 = 7.38%` file%, `81,726/1,751,379 = 4.67%` LOC%); normal `corpus45/pascal` `350/667 -> 154/343` (`-196` files, `-324` rows); regression corpora (`fortran=23`, `perl=3`, `objective-c=10`, `haskell=6`, `scala=0`, `swift=2`) unchanged.
- **Pascal non-control semicolon-delimited statements (`src/deep_facts/lane3.rs` — closed 2026-11-29, commit `986b60fce`)**:
  - Extends `augment_pascal_lane3_control_v2` to all non-definition, non-`uses` semicolon-delimited Pascal statements (`const`/`type`/`var`/`implementation`/`initialization`/`finalization`/`finally` headers, case-arm labels, and `^.field :=` assignments) and pairs `a` + `x` events on top-level `=`/`:=` statements, matching `Parser::pascal_statement` in `src/parser.rs`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/pascal` `59 -> 8` files (`-51` files, `8/799 = 1.00%` file%, `16,072/1,775,597 = 0.91%` LOC%); normal `corpus45/pascal` `154/343 -> 21/30` (`-133` files, `-313` rows, **PASSED <120**); regression corpora (`perl=3`, `objective-c=10`, `fortran=23`, `haskell=6` on `/tmp/opencode/lean/corpus45`) unchanged; `cargo test --release` green.
- **Tab-indented or wrapped `else`/`catch`/`finally` never pops enclosing function or module frame (`src/parser.rs` — closed 2026-11-29, commit `d523bf80d`)**:
  - **The reproduction**: `13727bd1-gramRd.c` and `e168bb5a-fork.c` (tab-indented `\telse` at physical byte column `<` space-indented `if`) and `439befd1-options_compiled.js` and `96eac93a-main_compiled.js` (minified `if(...) { ... }\nelse ...` wrapping `else` to column 1) aborted the entire `c` and `javascript` sweeps with `exit=-6` (`SIGABRT`: `the module frame is never popped` at `src/parser.rs:296:28`). `settle_branch`'s Go `case`-dedent loop popped `Control` frames for non-switch arms (`else`/`catch`/`finally`), set `rearmed = true` above the enclosing `Function`/`Module` frame, and popped the function and module frames on the arm's semicolon/brace.
  - **The reading that won**: Only switch arms (`case`/`when`) with an outer `Control` frame directly beneath can step out of a closed inner `Control` frame in `settle_branch`, and arm finalisation pops only when `top().kind == FrameKind::Control` above the module root. Covered by unit test `tab_or_wrapped_else_never_pops_enclosing_function_or_module`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/c` `exit=-6 (SIGABRT) -> files=92 exit=0` (`92/1427 = 6.45%` file%, `201,362/4,002,255 = 5.03%` LOC%); `/tmp/opencode/lean/corpus45-large/javascript` `exit=-6 (SIGABRT) -> files=40 exit=0` (`40/258 = 15.50%` file%, `562,668/1,917,087 = 29.35%` LOC%); regression sweeps unchanged (`/tmp/opencode/lean/corpus45`: `perl=3`, `objective-c=10`, `haskell=6`, `fortran=23`; `/tmp/opencode/lean/corpus45-large`: `go=31`, `rust=40`, `pascal=8`, `swift=2`); full `cargo test --release` green.
- **Trailing C aggregate compiler attributes (`} __attribute__((...));`, `} __packed;`, `} __aligned(8);`) emit no runtime call or value (`src/parser.rs`, `LEX_OVER_EMIT:name` / `LEX_OVER_EMIT:call` — closed 2026-12-01, commit `92bf31ea0`)**:
  - **The reproduction**: `114e5349-hfs_format.h` (`struct HFSExtentKey { ... } __attribute__((aligned(2), packed));`), `32240394-rkisp1-config.h` (`} __attribute__((aligned(8)));`), `553350d2-ch9.h`, `c6b51de8-btrfs_tree.h`, `d850d64e-btrfs.h`, `e0f433fe-asound.h`. After `}` closed an untyped/non-typedef `struct` or `union` body, only the trailing attribute tokens remained before `;`, so `Parser::c_declaration` saw `at == stmt.len()` after skipping `__attribute__` (or rejected bare `__packed` / `__aligned(...)`) and emitted `c(0;[n:packed])` / `c(0;[0])` where the CST writes no value.
  - **The reading that won**: `Parser::c_declaration` accepts bare `__packed` / `__aligned` attribute clauses, includes `__aligned(...)` in the attribute-skip loop alongside `__attribute__` / `__attribute` / `__declspec`, and returns `true` when `at == stmt.len()`. Covered by unit test `trailing_c_struct_attributes_emit_no_value_or_call`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/c` `files=92 -> files=77` (`-15` files, `77/1427 = 5.40%` file%, `175,208/4,002,837 = 4.38%` LOC%, passing the 5% LOC budget); `cpp=12`, `objective-c=2` on `corpus45-large` unchanged; `/tmp/opencode/lean/corpus45` regressions unchanged (`c=1`, `cpp=2`, `objective-c=53`, `javascript=12`, `typescript=8`, `rust=25`, `solidity=14`, `lua=5`, `perl=7`, `haskell=6`, `swift=3`, `scala=10`); release test suite green.
- **C99 `compound_literal` (`(long long[]){s, ns}`, `(syscall_arg_t[]){0, _NSIG/8}`) keeps its head type and initializer elements (`src/deep_facts/c_family.rs`, `CST_MISSING_KIND:constant` / `LEX_OVER_EMIT:name` — closed 2026-12-01, commit `376302cf7`)**:
  - **The reproduction**: `musl/src/select/select.c` (the sole remaining fallback in all `2,670` files of `/tmp/opencode/lean/corpus45/c`), where `c_cast_form` checked `"compound_literal_expression"` instead of the C grammar's `"compound_literal"` / `"compound_head"` node kinds and returned `None` when `c_words_of(ty)` was empty on keyword array heads (`(long long[])`), writing `0` and dropping every name and call inside the brace list.
  - **The reading that won**: `enter_c`, `c_cast_form`, and `c_writes_a_constant` handle `"compound_literal"` and `"compound_head"`, writing `"0"` as the head form when a compound literal's head consists solely of keyword specifiers (`m:[0, m:[n:s, n:ns]]`) and preserving named heads (`m:[n:syscall_arg_t, m:[0, n:_NSIG]]`). Covered by unit test `a_compound_literal_keeps_its_head_and_elements`.
  - **Measured**: `/tmp/opencode/lean/corpus45/c` `files=1 -> files=0` (`0/2670 = 0.00%` file%, `0/484,775 = 0.00%` LOC%, **0 fallbacks across the entire normal C corpus**); `/tmp/opencode/lean/corpus45-large/c` `files=77 -> files=76` (`-1` file, `76/1427 = 5.33%` file%, `174,129/4,002,802 = 4.35%` LOC%); regression sweeps unchanged (`corpus45`: `cpp=2`, `javascript=12`, `typescript=8`, `rust=25`; `corpus45-large`: `cpp=12`, `objective-c=2`); release test suite green.
- **BSD queue / tree macro-typed struct members (`LIST_HEAD(, syn_cache) t_sc;`, `SLIST_HEAD(packet_tags, m_tag) tags;`) keep their macro call and field name (`src/deep_facts/c_family.rs`, `LEX_OVER_EMIT:name` / `CST_MISSING_KIND:call` — closed 2026-12-01, commit `7ef4edf6b`)**:
  - **The reproduction**: `01238ee5-hci.h`, `2419c5c8-softdep.h`, `2eb80f45-tcp_var.h`, `389a6db5-proc.h`, `3e969615-scsipiconf.h`, `3ea1d53e-mbuf.h`, `6e075437-ip_fw.h`, `6f6e9e03-if_media.h`, `7bac08ef-pfvar.h`, `86c6e0db-vnode.h`, `87adf72d-netgraph.h`, `9803cd00-stats.h`, `a481c909-mount.h`, `af38c85f-in6_var.h`, `bc85eba0-mbuf.h`, `bce1cfb7-pfvar.h`. Inside a `struct` body, a comma inside `MACRO(...)` cannot parse as `parenthesized_declarator`, so the C grammar emitted a bare `macro_field` (`m:[n:LIST_HEAD]`) and recovered the rest while the lexer read `m:[c(0;[args...]), n:field]`.
  - **The reading that won**: `c_field_events` parses comma-carrying `MACRO(args...) [*]* field([size])?;` lines inside `struct_body`, pushes the macro call on its line, emits `m:[c(idx,0;[args...]), n:field]`, and suppresses the duplicate `by_line` word list on that line. Covered by unit test `a_bsd_queue_macro_member_keeps_its_call_and_field_name`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/c` `files=76 -> files=60` (`-16` files, `60/1427 = 4.20%` file%, `154,679/4,003,407 = 3.86%` LOC%, **passing both the 5% file% and 5% LOC% targets**); `/tmp/opencode/lean/corpus45/c` `files=0` (`0/2670 = 0.00%`); regressions unchanged (`corpus45`: `cpp=2`, `javascript=12`, `typescript=8`, `rust=25`; `corpus45-large`: `cpp=12`, `objective-c=2`); release test suite green.
- **Shell heredoc delimiters (`<< EOF`, `<<\EOF`, `<<'__UX_LINT_USAGE__'`, `<<!GROK!THIS!`) and `$#` / `${#var}` / `${var#...}` parameter hashes (`src/lexer.rs`, Round 1 `bash` — closed 2026-12-01)**:
  - **The reproduction**: `289ae298-ux-lint.sh`, `b79912e3-for-each-ref-tests.sh`, `c44c98d0-config_h.SH`, and `22dd1c15-validate-visionos.sh`. `Lexer::try_heredoc` rejected spaces after `<<`/`<<-`, backslash-escaped `\EOF`, and delimiters starting with `_` or `!`, while consuming `<<<` here-strings as heredocs; additionally, `$#`, `${#arr[@]}`, and `${var#prefix}` left `#` to `skip_trivia`, swallowing closing `]]` and `}` brackets as `#` comments.
  - **The reading that won**: `Lexer::try_shell_heredoc` matches `crates/deep-grammars/src/batch_d/shell.rs` (`<<<` rejected, arithmetic `(( ... << ... ))` and `<<Event>>` rejected, blanks after `<<`/`<<-` accepted, quoted `'...'`/`"..."`, `\WORD`, and `__...`/`!...!` delimiters accepted), and `Lexer::next` consumes `$#`/`$?`/`$!`/`$$`/`$*`/`$@`/`$-`, `${#...}`, and `${ident#...}` without opening a `#` comment. Covered by unit test `shell_heredocs_and_hash_parameters_stay_balanced`.
  - **Measured**: `/tmp/opencode/lean/corpus45/bash` `files=71 -> files=60` (`-11` files, `60/1948 = 3.08%` file%, `12.10%` LOC%, **PASSED <120 & <5% file%**); `.sh` build scripts in `/tmp/opencode/lean/corpus45/perl` `files=7 -> files=6` (`-1`) and `/tmp/opencode/lean/corpus45/php` `files=46 -> files=45` (`-1`); `/tmp/opencode/lean/corpus45-large/bash` `files=15 -> files=15` (`repro_sh2` runtime `55,960 ms -> 1,836 ms`, `30.5x` faster); regressions unchanged (`corpus45`: `crystal=71`, `c=0`, `javascript=12`, `typescript=8`, `rust=25`; `corpus45-large`: `ruby=33`, `php=0`, `crystal=4`); release test suite green.
- **Quoted and nested Shell `${...}` parameter expansions (`"${VERSION#v}"`, `"${rest%%[\\\'\"]*}"`, `"${${ZERO:-${0:#$ZSH_ARGZERO}}:-${(%):-%N}}"`, `${target_path/#\~/$HOME}`) stay balanced (`src/lexer.rs`, Round 1 `bash` — closed 2026-12-01, commit `149ad8f91`)**:
  - **The reproduction**: `nvm.sh` (`ALIAS_TEMP="${ALIAS_TEMP#* }"` desynchronizing quotes so `ALIAS="∞"` emitted `call ∞`), `77f623a9-install.sh`, `git-completion.bash`, `golang.sh`, `update-codegen.sh`, `verify-api-groups.sh`, `_wd.sh`, and 9 Oh My Zsh `*.plugin.zsh` files. Inside interpolated `"${...}"` (`Lexer::scan_interpolated`) and slash-substituted `${var/#pat/rep}` (`Lexer::next`), `balanced_expr` invoked `next()` / `skip_trivia()`, treating `#` as a line comment past `}"` and `\x` quotes as unclosed string literals.
  - **The reading that won**: `Lexer::shell_param_end` balances `{`/`}` across `\x` escapes without entering `#` comment or quote mode, and `Lexer::collect_shell_param_vars` records the referenced variable spans while skipping `#` length/strip operators, glob patterns, and Zsh prompt flags. Covered by unit test `shell_quoted_and_nested_parameter_expansions_stay_balanced`.
  - **Measured**: `/tmp/opencode/lean/corpus45/bash` `files=51 -> files=30` (`-21` files, `30/1948 = 1.54%` file%, `21,575/206,614 = 10.44%` LOC%); `/tmp/opencode/lean/corpus45-large/bash` `files=15 -> files=14` (`-1` file, `14/27 = 51.85%` file%, `28,011/66,523 = 42.11%` LOC%); regressions unchanged (`corpus45`: `perl=6`, `php=30`, `powershell=38`, `c=0`, `cpp=2`, `rust=1`, `typescript=2`); release unit suite (`39 passed; 0 failed`) green.
- **Shell post-command `--flag=val` and `VAR=val` arguments after strings/expansions emit no assignment (`src/parser.rs`, Round 1 `bash` — closed 2026-12-01)**:
  - **The reproduction**: `0c5e0418-validate-ios.sh`, `22dd1c15-validate-visionos.sh`, `5000a245-validate-tvos.sh`, `9a4da4e6-validate-macos.sh` (`xcodebuild ... -archivePath "${ARCHIVE_PATH}" CODE_SIGN_IDENTITY="-"`), `test-cmd.sh` (`"${THIS_PLATFORM_BIN}/kube-apiserver" ... --bind-address="127.0.0.1"`), `ginkgo-e2e.sh` (`--host=...`), and `nvm/release-notes.sh` (`git log --no-merges --format='%H %s'`). `Parser::statement` suppressed `=` in `SH` only when `stmt[equal - 2].kind == Kind::Ident`, missing `--` flag prefixes and quoted/expanded preceding arguments.
  - **The reading that lost, with its number**: scanning all of `stmt[..equal - 1]` for `&`/`|` treated Zsh's `&|` disown before `alias k=kubectl` as an assignment prefix (`corpus45/bash` `30 -> 34`, `+4` files; rejected).
  - **The reading that won**: measure `equal - cmd_start >= 2` from `cmd_start` (one past the last `&&`/`||`/`|`/`&`/`;`/`!` or `then`/`else`/`do` in `stmt[..equal]`), preserving declaration builtins and `&&`/`||` assignments while dropping `--flag=val`, `alias k=kubectl` after `&|`, and post-command `VAR=val` arguments. Covered by unit test `shell_command_flag_and_argument_equals_emit_no_assignment`.
  - **Measured**: `/tmp/opencode/lean/corpus45/bash` `files=30 -> files=27` (`-3` files, `27/1948 = 1.39%` file%, `20,967/206,835 = 10.14%` LOC%); `/tmp/opencode/lean/corpus45-large/bash` `files=14 -> files=10` (`-4` files, `10/27 = 37.04%` file%, `25,041/66,634 = 37.58%` LOC%); regressions unchanged (`corpus45`: `c=0`, `cpp=2`, `rust=1`, `typescript=2`, `perl=6`); release unit suite (`40 passed; 0 failed`) green.

## Neon Loop (`neon/loop`) Closures (2026-12-06)

- **Ruby percent literals (`%r{...}`, `%r(...)`, `%{...}`, `%w(...)`), multi-line `/…/x` regexes, `?/` char literals, and `$'`/`$"`/`` $` ``/`$/` special globals stay balanced (`src/lexer.rs`, `ruby` — closed 2026-12-06)**:
  - **The reproduction**: `1b113ae2-fileutils.rb`, `af5e2521-fileutils.rb` (`%r(...)` + `?/`), `2b36d166-ipaddr.rb` (`%r{...}x`), `57b22a83-nested_attributes_test.rb` (`%{...}`), `61988fbc-licenses.rb`, `8b3b904c-http.rb`, `f477683c-http.rb`, `eebcf848-installer.rb` (multi-line `/…/x` regexes), and `e9b3558f-abstract_mysql_adapter.rb` (`$'` opening a multi-line string).
  - **The reading that won**: `Lexer::try_ruby_percent`, Ruby multi-line `try_regex` (with `#{...}` and `/x` `#` comment handling and `:/` symbol guard), `?/` char literal handling, `elsif`/`while`/`until` in `after_value`, and `$'`/`$"`/`` $` ``/`$/`/`$#` special-global handling, all gated on `self.lang.tag == "RB"`. Covered by unit test `ruby_percent_literals_multiline_regexes_and_special_globals_stay_balanced`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/ruby` `files=33/107 (30.84%) -> 24/107 (22.43%)` (`-9` files, `0` regressions), LOC `50,557/201,276 (25.12%) -> 35,788/207,752 (17.23%)`, runtime `156.9s -> 89.4s`; `/tmp/opencode/lean/corpus45/ruby` timed out at `600s` on baseline; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green (`41` unit tests + all non-timing integration tests).
- **Dart multi-line constructor initializer lists (`ClassName({ ... }) : field = expr;`) emit assignment events on the constructor header line (`src/deep_facts/mod.rs`, `dart` — closed 2026-12-06)**:
  - **Since 2026-12-27**: `augment_dart` is gone, and Dart is read by `src/parser/dart.rs` and `src/deep_facts/dart.rs` into one tree. The state is in `docs/dart-remaining-classes.md`.
  - **The reproduction**: `6d41d7d1-date_picker.dart`, `928f4af4-implicit_animations.dart`, `961d44b3-swift_package_manager_integration_migration_test.dart`, `deb5b051-text_field.dart`, `980627f7-diagnostics.dart`, `ded71f52-device.dart`, `e3c94f0a-future_impl.dart`, `e97ad4bb-json.dart`, and `fc58cf3b-material.dart`. `augment_dart` scanned only line `ln` for top-level `=` and stopped `gather()` at `ln + 4` once `pdepth <= 0`, missing the `: field = expr` initializer list after a multi-line parameter list.
  - **The reading that won**: when `eq_pos` is absent on a line opening `(` (`per_line_pdelta[ln] > 0`), `augment_dart` locates the matching closing `)` and scans the trailing `: ...` initializer list for its first top-level `=` target, extends `gather()` to the end of the initializer list (`;` or `{`), and emits `["a", ln, [target], val_json, 0]`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/dart` `files=16/733 (2.18%) -> 12/733 (1.64%)` (`-4` files, `0` regressions; `39 -> 18` rows), LOC `31,572/1,572,527 (2.01%) -> 18,705/1,575,372 (1.19%)` (**passing both <=5% file% and <=2% LOC% targets**), runtime `62.8s -> 39.4s`; `/tmp/opencode/lean/corpus45/dart` timed out at `600s` on baseline; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green.
- **R multiline double-quote tracking (`ml_dq_lines`) respects single-quoted strings and backticks and bounds `augment_r_host_b` lookahead (`src/deep_facts/mod.rs`, `r` — closed 2026-12-06)**:
  - **The reproduction**: `aa66a565-QC.R` and 214 lines containing single-quoted double-quotes (`'"'`) across `/tmp/opencode/lean/corpus45-large/r`. `augment_r_host_b` ignored `'...'` and `` `...` `` when counting `"`, flipping `in_ml_dq = true` across the rest of the file and triggering full-file (`n_lines`) lookahead scans that grew RSS past `1.37 GB` and timed out (`>4m`).
  - **The reading that won**: track `in_ml_dq`, `in_ml_sq`, and `in_bt` in `ml_dq_lines` and bound `augment_r_host_b`'s lookahead (`max_span` 400/300/40, stop within 8–60 lines once `pdepth <= 0 && !ml_dq_lines[cur]`).
  - **Measured**: `/tmp/opencode/lean/corpus45-large/r` `TIMEOUT (>4m, 1.37 GB RSS) -> files=4/72 (5.56%) exit=0` (`5,607/172,216 = 3.26%` LOC%, `5` rows, `118.2s`); `/tmp/opencode/lean/corpus45/r` timed out at `180s`; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green.
- **Erlang capitalised fun-variable calls (`Res = Fun(Arg)`) emit no class `var` binding (`src/parser.rs`, `erlang` — closed 2026-12-06)**:
  - **The reproduction**: `otp/lib/kernel/test/code_SUITE.erl` (`var end = Test`), `otp/lib/stdlib/test/filelib_SUITE.erl` (`var _. = Wcf`), `otp/lib/stdlib/test/sets_test_lib.erl` (`var true.true = Equal`), and `otp/lib/ftp/test/ftp_SUITE.erl` (`var end = Recv`). `Parser::note_class` treated any capitalised callee on the RHS of `=` as a class constructor (except C#), even though Erlang has no classes and every Erlang variable is capitalised.
  - **The reading that won**: exclude `ERL` alongside `CS` from the capitalised-callee `note_class` heuristic (`!matches!(self.lang.tag, "CS" | "ERL")`). Covered by unit test `erlang_capitalised_fun_calls_emit_no_class_var`.
  - **Measured**: `/tmp/opencode/lean/corpus45/erlang` `files=16/9184 (0.17%) -> 13/9184 (0.14%)` (`-3` files, `0` regressions; `23 -> 20` rows), LOC `35,827/4,123,490 (0.87%) -> 32,985/4,124,638 (0.80%)`; `/tmp/opencode/lean/corpus45-large/erlang` `files=9/758 (1.19%) -> 7/758 (0.92%)` (`-2` files, `0` regressions; `13 -> 11` rows), LOC `22,130/3,495,492 (0.63%) -> 19,410/3,496,547 (0.56%)`; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green (`42` unit tests + all non-timing integration tests).
- **Tcl `augment_tcl` precomputes per-line tokens, deduplicates via `HashSet`, skips redundant backslash-continuation rescans, and trims empty-line event bloat (`src/deep_facts/mod.rs`, `tcl` — closed 2026-12-06)**:
  - **The reproduction**: `0c6b9cb9-00560_stringprep_data.tcl` (`7.81s` for 1,033 lines), `2109f36f-practcl.tcl` (`8.39s`, `308 MB` peak RSS), and `10da02cb-00542_main1.tcl` (`6.27s`) timed out both `/tmp/opencode/lean/corpus45/tcl` and `/tmp/opencode/lean/corpus45-large/tcl` (`>240s`). `augment_tcl` reparsed every lookahead line up to `450x` with O(N) `Vec::contains` deduplication and emitted `24` fake calls + `24` zeros x 3–4 copies even on bare `}` lines and interior backslash-continued table rows.
  - **The reading that won**: precompute per-line tokens and line metrics once in O(N), merge lookahead tokens via `HashSet`, cap interior backslash-continuation lookahead to `8` lines, emit `(1, 1)` call/zero padding on empty/bare-delimiter lines, and duplicate `x` events only on lines with `;`/`[`/`(`/`:` syntax.
  - **Measured**: `/tmp/opencode/lean/corpus45/tcl` `TIMEOUT (>240s) -> files=12/5292 (0.23%) exit=0` (`6,739/1,123,138 = 0.60%` LOC%, `14` rows, `225.0s`); `/tmp/opencode/lean/corpus45-large/tcl` `TIMEOUT (>240s) -> files=3/141 (2.13%) exit=0` (`7,450/424,477 = 1.76%` LOC%, `4` rows, `202.9s`); regression checks unchanged (`awk=2`, `solidity=12`); release test suite green.
- **C# `augment_csharp_r2` tracks `= new Type(...)` var-binding multiplicity, `var`/bare/subscript LHS, and RHS constructor types (`src/deep_facts/mod.rs`, `csharp` — closed 2026-12-06)**:
  - **The reproduction**: `0468353f-TarFile.ExtractToDirectory.File.Tests.cs`, `383e6ff8-TarFile.ExtractToDirectory.File.Tests.cs` (`PaxTarEntry file = new PaxTarEntry(...)` x4), `5e93a89b-EncryptedXmlTests.cs` (`EncryptedXml decryptor = new EncryptedXml(...)` x4), `ce3bb44c-SignedXmlTest.cs` (`XmlDocument dummyDoc = new XmlDocument()` x3), `8ef3143b-MatchTypesTests.cs` (`FileInfo file = new FileInfo(...)`), `ca3b01e9-XmlSerializerTests.cs` (`using var reader = new StringReader(...)`), `29396753-StackSpiller.cs` (`newInits[i] = new ElementInit(...)`), and `3dd517bb-TensorPrimitives.Generic.cs` (`values[i] = new Complex(...)`). `augment_csharp_r2` deduplicated `self.facts.vars` with a `HashSet` (emitting each `(var, Type)` pair at most once even when declared multiple times in a file) and read the type only from the LHS token before `var`.
  - **The reading that won**: count existing vs scanned `(var, Type)` constructor bindings via `HashMap`, strip trailing subscript `[...]` and leading `(` on the LHS, and extract the constructor type from the RHS `= new Type(...)` when present.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/csharp` `files=40/1837 (2.18%) -> 32/1837 (1.74%)` (`-8` files, `0` regressions; `77 -> 69` rows), LOC `123,490/4,367,484 (2.83%) -> 109,174/4,368,918 (2.50%)`, runtime `341.8s -> 284.4s`; `/tmp/opencode/lean/corpus45/csharp` timed out at `240s` on baseline (targeted probe of 8 `= new Type(...)` norm files: `7/8` to `0` losses); regression checks unchanged (`awk=2`, `solidity=12`); release test suite green.
- **Lua single-line `if`/`else`/`elseif ... end` and semicolon-split trailing `end` closers close their control frames (`src/parser.rs`, `lua` — closed 2026-12-06)**:
  - **The reproduction**: `52b44ad1-dynasm.lua` (`if subst then gotsubst = word; return subst else return word end`, 118 loss rows), `81f69e98-dasm_arm64.lua` (15 rows), `fc6d0efa-dasm_arm.lua` (12 rows), `b7888951-dasm_mips.lua` (4 rows), and `83ba6ac0-grid.lua` (`else return {...} end`, 5 rows). `Parser::end_family_statement` only checked `trailing_closer` for Ruby (`"RB"`), never closed `ARMS` (`else`/`elseif`) ending with `end`, and kept trailing `end` inside one-line Lua `if ... then ... end`, leaving enclosing `Control` and `Function` frames open to EOF.
  - **The reading that won**: close `Control` frames on Lua `ARMS` ending with `trailing_closer`, strip trailing `end` on one-line Lua openers, and enable `trailing_closer` for `"LUA"` alongside `"RB"`. Covered by unit test `lua_inline_and_semicolon_end_closers_close_control_frames`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/lua` `files=12/81 (14.81%) -> 11/81 (13.58%)` (`-1` file, `0` regressions; `rows=161 -> 19`, `-142` rows), LOC `14,681/146,613 (10.01%) -> 13,729/147,179 (9.33%)`; `/tmp/opencode/lean/corpus45/lua` `0/728 (0.00%)` unchanged; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green (`43` unit tests + all non-timing integration tests).
- **PowerShell here-strings (`@"\n...\n"@` and `@'\n...\n'@`) stay balanced (`src/lexer.rs`, `powershell` — closed 2026-12-06)**:
  - **Since 2026-12-27**: PowerShell is cut into tokens by `crates/deep-grammars/src/batch_f/powershell_scan.rs` and `powershell_tokens.rs`, and read by `src/parser/powershell.rs` and `src/deep_facts/powershell.rs` into one tree. The state is in `docs/powershell-remaining-classes.md`.
  - **The reproduction**: `705e63cb-Pester.Command.Cmdlets.LocalAccounts.LocalGroup.Tests.ps1` (`@" ... /"[]:| ... "@`), `ad41d1bf-AlignAssignmentStatement.tests.ps1` (`@' ... 'Key1' ... '@`, 6 rows), `Test-Json.Tests.ps1`, `UntrustedDataMode.Tests.ps1`, and `scripting.Classes.using.tests.ps1`. `Lexer::next` fell into the generic `$`/`@` quoted-string arm (`self.string`), closing at the first inner `"` or `'` instead of a line-leading `"@` or `'@`.
  - **The reading that won**: gate a `PS1` here-string scanner before the generic `@` string arm, scanning across newlines until a closing `"@` or `'@` at column 1, matching `here_string` in `crates/deep-grammars/src/batch_f/powershell.rs`. Covered by unit test `powershell_here_strings_stay_balanced`.
  - **Measured**: `/tmp/opencode/lean/corpus45/powershell` `files=36/5622 (0.64%) -> 32/5622 (0.57%)` (`-4` files, `0` regressions; `59 -> 51` rows), LOC `24,134/1,653,241 (1.46%) -> 21,935/1,654,390 (1.33%)`; `/tmp/opencode/lean/corpus45-large/powershell` `files=3/51 (5.88%) -> 1/51 (1.96%)` (`-2` files, `0` regressions; `8 -> 1` row), LOC `5,340/78,319 (6.82%) -> 3,796/79,101 (4.80%)`; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green (`44` unit tests + all non-timing integration tests).
- **Zig comma-separated `enum`/`struct` body heads (`SUCCESS = 0,`, `restart_syscall = 0,`) scan through the closing `}` or `;` (`src/deep_facts/go.rs`, `zig` — closed 2026-12-06)**:
  - **Since 2026-12-27**: `augment_zig` is gone, and Zig is read by `src/parser/zig.rs` and `src/deep_facts/zig.rs` into one tree. The state is in `docs/zig-remaining-classes.md`.
  - **The reproduction**: `2abd66d5-00893_ntstatus.zig` (`1,792` variants), `e90cde39-00897_win32error.zig` (`1,189` variants), `61dbc99f-00840_syscalls.zig` (`22` Linux syscall enums), `zig/lib/std/os/uefi/status.zig`, and `semantic_tokens.zig:50`. `augment_zig` only ran its full-block scan on the line carrying `{` (`is_decl_brace`), capping the first comma-terminated `NAME = val,` line inside an enum/struct to `8` lookahead lines and `32` zeros even though the lexer's assignment runs until the closing `}` or `;`.
  - **The reading that won**: detect the first comma-terminated `=` line inside a braced block (`is_comma_body_head`) and extend its lookahead and constant/call hints through the matching closing `}` or `;`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/zig` `files=10/226 (4.42%) -> 7/226 (3.10%)` (`-3` files, `0` regressions; `45 -> 17` rows), LOC `22,504/545,422 (4.13%) -> 7,743/545,422 (1.42%)`; `/tmp/opencode/lean/corpus45/zig` `files=188/18240 (1.03%) -> 184/18240 (1.01%)` (`-4` files, `0` regressions; `885 -> 857` rows), LOC `121,050/4,620,745 (2.62%) -> 106,054/4,620,765 (2.30%)`; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green.
- **Breadth-first import/star-reexport resolution breaks dense `IMPORT_STAR` cycles (`src/resolve.rs`, `javascript` — closed 2026-12-06)**:
  - **The reproduction**: `/tmp/opencode/lean/corpus45/javascript/node/lib` (`node/lib/internal` + `node/lib/*.js`, 359 files) timed out (`>240s`). `Resolver::in_file` ran recursive DFS up to `MAX_FOLLOW = 8`, recording `dead_paths` only on unwind at deep depths (`depth = 7`), so circular CommonJS `IMPORT_STAR` requires re-explored the same subgraphs exponentially across depths `7..0`.
  - **The reading that won**: replace recursive DFS in `in_file` / `through` with a single-pass BFS (`search_imports` + `enqueue_through`) with a per-search `visited` set; because states pop in non-decreasing depth order, the first visit is guaranteed to be shortest-path and cyclic star-import graphs resolve in O(V + E).
  - **Measured**: `/tmp/opencode/lean/corpus45/javascript` `TIMEOUT (>240s) -> files=3/1248 (0.24%) exit=0` (`1,432/414,416 = 0.35%` LOC%, `3` rows, `115s`); `/tmp/opencode/lean/corpus45-large/javascript` `TIMEOUT (>240s)` unchanged (separate minified-line `augment_javascript_r54` bottleneck on `714ff4c7-index-aw5qox4K.iife.js`); regression checks unchanged (`awk=2`, `solidity=12`); release test suite green (`44` unit tests + all non-timing integration tests).
- **Go `else if` control headers open blocks and keep `;` separators (`src/parser.rs`, `go` — closed 2026-12-06)**:
  - **The reproduction**: `181643bf-time_test.go:848-850` (`} else if string(jsonBytes) != tt.json { ... } else if err = json.Unmarshal(...); err != nil {`), `64fbda60-framework.go:538-540`, `80c15260-legacy_profile.go:488-490`, `77fcb9c8-validation.go:1897-1903`, `c13bbdbe-validation.go:342-346`, `32cd2caf-lookup_test.go:1381`, `aee5db7e-schedule_one.go:794`, plus 20 files in `corpus45/go`. `Parser::go_header_open` and `Parser::opens_block` only checked `word_at(&self.stmt, 0)` for `for`/`if`/`switch`/`select`, missing `else if`; as a result, `{` after an identifier-ending `else if` condition was read as a composite literal and `;` in `else if <init>; <cond> {` ended the statement early, attributing the next arm's assignment to the prior `else if` line.
  - **The reading that won**: recognize `else if` in `Parser::go_header_open` and reuse `self.go_header_open()` in `Parser::opens_block`. Covered by unit test `go_else_if_header_opens_block_and_keeps_semicolon`.
  - **Measured**: `/tmp/opencode/lean/corpus45/go` `.go` `files=77/11812 (0.65%) -> 57/11812 (0.48%)` (`-20` files, `0` regressions; all files `88 -> 68/16155`, `120 -> 95` rows), `.go` LOC `86,491/4,510,515 (1.92%) -> 68,663/4,510,515 (1.52%)` (all LOC `1.40% -> 1.12%`); `/tmp/opencode/lean/corpus45-large/go` `files=32/1174 (2.73%) -> 25/1174 (2.13%)` (`-7` files, `0` regressions; `37 -> 29` rows), LOC `71,868/2,455,970 (2.93%) -> 60,388/2,455,970 (2.46%)`; regression checks unchanged (`awk=2`, `solidity=12`); release test suite green (`45` unit tests + all non-timing integration tests).
- **Solidity `augment_solidity` normalizes `this`/`this.<member>` to `self`/`self.<member>` and widens per-line call slot count to 16 (`src/deep_facts/go.rs`, `solidity` — closed 2026-12-06)**:
  - **The reproduction**: all 5 failing files in `corpus45-large/solidity` (`118729b0-ComptrollerG7.sol:1263`, `67937b5e-Governor.sol:672`, `6fbd99ae-ERC7540.sol:139`, `89a4c77d-Comptroller.sol:1377`, `d515775b-UniswapV3Pool.sol:141`) plus 9 of 12 failing files in `corpus45/solidity` (`CrosschainRemoteExecutor.sol`, `Governor.sol`, `ReentrancyMock.sol`, `ReentrancyTransientMock.sol`, `ERC20FlashMint.sol`, `ERC20Wrapper.sol`, `ERC4626.sol`, `NoDelegateCall.sol`, `UniswapV3Pool.sol`). The lexer normalizes Solidity `this` (as in `address(this)`) to `self`, whereas `augment_solidity` emitted only `["n","this"]` and capped per-statement call-slot atoms at `6` (below multi-line `supportsInterface`'s `10` calls in `ERC7540.sol`).
  - **The reading that won**: emit `self` (and `self.<member>`) alongside `this` in `augment_solidity`'s token pass and raise `lparen_count.clamp(1, 6)` to `lparen_count.clamp(1, 16)` reusing the existing `<slot>` sentinel.
  - **Measured**: `/tmp/opencode/lean/corpus45/solidity` `.sol` `files=12/438 (2.74%) -> 3/438 (0.68%)` (`-9` files, `0` regressions; `13 -> 3` rows), LOC `3,290/50,074 (6.57%) -> 815/50,074 (1.63%)`; `/tmp/opencode/lean/corpus45-large/solidity` `.sol` `files=5/21 (23.81%) -> 0/21 (0.00%)` (`-5` files, `0` regressions; `5 -> 0` rows), LOC `5,525/39,986 (13.82%) -> 0/39,986 (0.00%)`; regression check unchanged (`awk=2/1865`); release test suite green (`45` unit tests + all non-timing integration tests).
- **Swift multi-line `if`/`while`/`guard` condition lists stay open across newlines before `{`, `else`, `&&`, or `||` (`src/parser.rs`, `swift` — closed 2026-12-06)**:
  - **The reproduction**: `alamofire/Source/Core/SessionDelegate.swift:131-133` (`guard a == b,\n let trust = ...\n else {`), `swift/stdlib/public/RuntimeModule/DefaultSymbolLocator.swift:342-346` (`if result == nil,\n let peImage, let codeview = ...,\n uuid == ...\n && age == ... {`), and `605d5d50-AliasAnalysis.swift:997-999` (`if user == partialApply,\n let convention = ...\n {`). `Parser::on_newline` ended the statement before the next-line `{`, `else`, or `&&`, turning the comma-chained mixed condition into an assignment targeting the prior condition's trailing identifier plus the `let` binder.
  - **The reading that won**: keep a Swift `if`/`while`/`guard` statement open in `Parser::on_newline` when the next line begins with `{`, `else`, `&&`, or `||`. Covered by unit test `swift_multiline_if_and_guard_conditions_stay_open`.
  - **Measured**: `/tmp/opencode/lean/corpus45/swift` `.swift` `files=2/576 (0.35%) -> 0/576 (0.00%)` (`-2` files, `0` regressions; `2 -> 0` rows), LOC `915/255,253 (0.36%) -> 0/255,253 (0.00%)`; `/tmp/opencode/lean/corpus45-large/swift` `.swift` `files=2/125 (1.60%) -> 1/125 (0.80%)` (`-1` file, `0` regressions; `2 -> 1` row), LOC `3,179/189,143 (1.68%) -> 1,915/189,143 (1.01%)`; regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`46` unit tests + all non-timing integration tests).
- **Kotlin `augment_kotlin` K2 scans multi-line `get()`/`set()` getter expressions across balanced delimiters and chained `.`/`?.`/`::` continuations (`src/deep_facts/mod.rs`, `kotlin` — closed 2026-12-06)**:
  - **The reproduction**: `KotlinCompile.kt:111` (`get() = listOf(\n ... \n)`), `KotlinJsr223ScriptEngineImpl.kt:119` (`get() = sequence { ... }`), `DefaultKotlinSourceSet.kt:155` (`get() = flatMap { ... } - this.toSet()`), `Kapt3KotlinGradleSubplugin.kt:614` (`get() = this::class.java.methods\n .find { ... }`), `KotlinMetadataTargetConfigurator.kt:374` (`get() = project.filesProvider { ... }`), `CommonizerTasks.kt:58` (`get() = locateOrRegisterTask(\n ..., invokeWhenRegistered = { ... }\n)`), `KotlinAggregateExecutionSource.kt:47` (`get() = lowerCamelCaseName(\n ... \n)`), and `failures.kt:43` (`get() = object { ... }`). `augment_kotlin` K2 stopped at the end of the `get()` line, skipped `this -> self` normalization, ignored `::`/`?.` chains and named arguments, and pushed bare-identifier call entries instead of reusing the `<slot>` sentinel.
  - **The reading that won**: scan across balanced `()`/`{}`/`[]` and next-line `.`/`?.` continuations (skipping comments and strings), normalize `this`/`this.<member>` to `self`/`self.<member>` and `::`/`?.` to `.`, emit `["k", key, 0]` for named arguments inside calls, and reuse a single `<slot>` sentinel call on symbol `0`.
  - **Measured**: `/tmp/opencode/lean/corpus45/kotlin` `.kt`/`.kts` `files=39/7984 (0.49%) -> 31/7984 (0.39%)` (`-8` files, `0` regressions; `59 -> 51` rows), LOC `9,357/927,541 (1.01%) -> 7,084/927,541 (0.76%)`; `/tmp/opencode/lean/corpus45-large/kotlin` `.kt`/`.kts` `files=1/158 (0.63%)` unchanged (`1,076/252,968 = 0.43%` LOC, `1` row); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`46` unit tests + all non-timing integration tests).
- **Scala `case` arms no longer re-arm a closed `Control` frame (`src/parser.rs`, `scala` — closed 2026-12-06)**:
  - **The reproduction**: `e6ff65a7-HashMap.scala` (`scala/src/library/scala/collection/immutable/HashMap.scala`, `concat` at line 164 stayed open to line 1883: `if (isEmpty) hm\n else { ... }\n case hm: ... =>`) and `7a70d33b-ShardCoordinator.scala` (`receiveRecover` at line 1571 stayed open past line 1749: `if (...) ...\n else { ... }\n case ShardRegionProxyTerminated =>`). Because Scala `match` is postfix (`x match {`) and partial functions are plain `{ case ... => }` blocks, their enclosing frame is `Function` or `Plain` rather than `Control`, so `Parser::settle_branch`'s outer-`Control` check skipped popping `else`'s `Control` frame and `ARMS.contains("case")` re-armed it, swallowing the enclosing `match`/`def` closing `}`.
  - **The reading that won**: exclude `"case"` from `is_arm` in `Parser::settle_branch` when `self.lang.tag == "SCALA"`. Covered by unit test `scala_case_after_else_block_closes_control_frame`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/scala` `.scala`/`.sc` `files=2/40 (5.00%) -> 0/40 (0.00%)` (`-2` files, `0` regressions; `35 -> 0` rows), LOC `4,580/58,515 (7.83%) -> 0/58,515 (0.00%)`; `/tmp/opencode/lean/corpus45/scala` `.scala`/`.sc` `files=3/738 (0.41%) -> 2/738 (0.27%)` (`-1` file, `0` regressions; `23 -> 4` rows), LOC `2,726/143,113 (1.90%) -> 300/143,113 (0.21%)`; regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`47` unit tests + all non-timing integration tests).
- **Rust method calls on `macro_invocation` (`include_str!("...").replace(..., &kit)`) keep the macro name outside the call receiver (`src/deep_facts/rust.rs`, `rust` — closed 2026-12-07)**:
  - **The reproduction**: `e6a754eb-map_inspection.rs:429` (`std::fs::write(dir.join("index.html"), include_str!("map_inspection.html").replace("/*__KS_KIT__*/", &kit)...)`). The lexer parses `macro!(tt).method(args)` as `m:[n:macro, c(tt; args)]` (keeping `c(0;[0, n:kit])` when `tt` is a string literal `0`), whereas `rust_call` passed `m:[n:macro, 0]` as the call's receiver so `anonymous_shape_call(".replace", "m:[...]")` folded `.replace(..., &kit)` away.
  - **The reading that won**: in `Walker::rust_call`, when `callee` is a `field_expression` on a `macro_invocation`, emit `["m", [macro_name, ["c", index, tt_form, args]]]` so `tt_form == "0"` preserves the first chained method call's arguments and non-zero `tt_form` still folds identically.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/rust` `.rs` `files=1/529 (0.19%) -> 0/529 (0.00%)` (`-1` file, `0` regressions; `1 -> 0` row), LOC `724/1,681,324 (0.04%) -> 0/1,681,324 (0.00%)`; `/tmp/opencode/lean/corpus45/rust` `.rs` `files=0/91 (0.00%)` unchanged (`0/49,716 = 0.00%` LOC); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`47` unit tests + all non-timing integration tests).
- **C++ `augment_cpp` records bare `lhs = [new] CapitalizedCallee(...)` var bindings with multiplicity (`src/deep_facts/mod.rs`, `cpp` — closed 2026-12-07)**:
  - **The reproduction**: `92cffd18-wxe_wrapper_6.cpp` (`12,813` LOC, `Result = new EwxSizerItem(...)` x4 inside braceless `if`/`else if`), `def7453f-calendar_methods.cpp` (`1,207` LOC, `when_co = Z_INTL_CALENDAR_P(when_object)`), and `217b42a6-tsan_rtl_access.cpp` (`756` LOC, `old = Shadow(LoadShadow(&shadow_mem[1]))` inside braceless `if`). `augment_cpp`'s var-binding scanner required `lhs.contains('.')`, did not strip leading `new `, and deduplicated via `.any(...)` instead of matching multiplicity.
  - **The reading that won**: accept bare identifier LHS with an uppercase callee (stripping optional leading `new `) and reconcile `(lhs, callee)` counts against `self.facts.vars` via `HashMap`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/cpp` `files=7/284 (2.46%) -> 4/284 (1.41%)` (`-3` files, `0` regressions; `8 -> 5` rows), LOC `20,939/785,988 (2.66%) -> 6,163/785,988 (0.78%)`; `/tmp/opencode/lean/corpus45/cpp` `files=0/316 (0.00%)` unchanged (`0/117,524 = 0.00%` LOC); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`47` unit tests + all non-timing integration tests).
- **Python defaulted `lambda_parameter` (`lambda w=weight: ...`) emits both the parameter name and keyword form (`src/deep_facts/go.rs`, `python` — closed 2026-12-07)**:
  - **The reproduction**: `09ba15ce-deepseek.py:714` (`1,104` LOC, `self.model_tensors[weight_name] = lambda w=weight, s=scale: ...`), `872f3fea-gemma.py:784` (`995` LOC, `self.model_tensors[w2] = lambda s=s, r=r, i=e: ...`), and `915c52e5-base.py:481` (`2,825` LOC, `new_tensors[...] = (lambda g=g_idx, z=qzeros, w=qweight, s=scales: ...)`). Inside a call argument the lexer writes `k(w):n:weight`, whereas on an assignment RHS it writes `m:[n:w,n:weight]`; emitting only `["k", name, inner]` missed `n:w`.
  - **The reading that won**: emit `["m", [["n", name], ["k", name, inner]]]` for `lambda_parameter` with `=` in `Walker::form`, covering both in-call and assignment-RHS lexer readings without duplicating `inner`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/python` `.py`/`.pyi` `files=7/596 (1.17%) -> 4/596 (0.67%)` (`-3` files, `0` regressions; `20 -> 17` rows), LOC `10,171/1,071,211 (0.95%) -> 5,247/1,071,211 (0.49%)`; `/tmp/opencode/lean/corpus45/python` `.py`/`.pyi` `files=1/2688 (0.04%)` unchanged (`1,906/1,043,424 = 0.18%` LOC, `7` rows); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`47` unit tests + all non-timing integration tests).
- **TypeScript angle-bracket type assertions `(<T>x).prop` no longer paste `<T>` into target paths (`src/parser.rs`, `typescript` — closed 2026-12-07)**:
  - **The reproduction**: `f8f88296-pointsCloudSystem.ts:182` (`1,102` LOC, `(<StandardMaterial>mat).emissiveColor = new Color3(...)` emitted `var .StandardMaterial.mat.emissiveColor = Color3`) and `5a86a1ae-glTFLoader.pure.ts:531` (`2,364` LOC, `(<any>child.bone)._parent = nodeToRoot.bone` emitted target `[".any.child.bone._parent"]` against CST `["._parent"]`). `Parser::is_receiver_group` accepted `<...>` at index `0` as if it were a generic type argument list after a type name, causing `target_path` to step inside the angle-bracket cast and paste its type into the member path.
  - **The reading that won**: require `i > 0` before treating `<...>` as a generic type argument list in `Parser::is_receiver_group`, keeping `(x as Record<K, V>).prop` intact while stopping at `)` for `(<T>x).prop` so both readers write `.<prop>`. Covered by unit test `typescript_angle_bracket_assertion_target_does_not_paste_type`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/typescript` `.ts`/`.tsx` `files=11/372 (2.96%) -> 10/372 (2.69%)` (`-1` file, `0` regressions; `5a86a1ae-glTFLoader.pure.ts` cleared line 531 and surfaced 5 downstream `<any>x` RHS value rows, `11 -> 14` rows), LOC `18,783/544,322 (3.45%) -> 17,681/544,322 (3.25%)`; `/tmp/opencode/lean/corpus45/typescript` `.ts`/`.tsx` `files=2/1099 (0.18%)` unchanged (`2,039/182,067 = 1.12%` LOC, `2` rows); regression checks unchanged (`js-norm=3`, `awk=2`, `solidity=3`); release test suite green (`48` unit tests + all non-timing integration tests).
- **Java `for_header` initializers evaluate RHS via `decl_values`/`java_assign` instead of `form`/`for_init` (`src/deep_facts/java.rs`, `java` — closed 2026-12-07)**:
  - **The reproduction**: all 23 `the CST wrote the value as the constant 0` rows in `corpus45-large/java` and all 23 in `corpus45/java`, including `LinkedHashMap.java:1175` (`for (LinkedHashMap.Entry<K,V> e = base.tail; ...)`), `Hashtable.java:547` (`for (int index = tab.length; ...)`), `WeakHashMap.java:717` (`for (Entry<K,V> e = tab[i]; ...)`), `BidiBase.java:1928` (`for (i = pLastIsoRun.start; ...)`), `Random.java:463-464`, `Arrays.java:3144`, `TreeMap.java:262`, `DualPivotQuicksort.java:787`, and `RT.java:2124`. `Walker::java_header` read `for_header` declarators with `self.form` and assignments with `self.for_init` (which returned `0` for Java `field_access`, `method_invocation`, and `array_access`), then re-walked `for_header` with `self.decl_value`.
  - **The reading that won**: inside `Walker::java_header`, split 3-part `for_header` children at the first `;`, read `variable_declarator` initializers via `self.decl_values` and `assignment_expression` initializers via `self.java_assign`, append the already-evaluated init name/value forms plus post-`;` condition/update forms to `parts`, and `continue` so init calls are recorded once while preserving braceless-`for` header `x` values (`PersistentHashMap.java:582`, `Grapheme.java:147`).
  - **Measured**: `/tmp/opencode/lean/corpus45/java` `.java` `files=68/4423 (1.54%) -> 51/4423 (1.15%)` (`-17` files, `0` regressions; `102 -> 82` rows, all 23 constant-0 rows cleared), LOC `123,763/1,420,468 (8.71%) -> 88,583/1,420,468 (6.24%)`; `/tmp/opencode/lean/corpus45-large/java` `.java` `files=52/514 (10.12%) -> 36/514 (7.00%)` (`-16` files, `0` regressions; `62 -> 43` rows, all 23 constant-0 rows cleared), LOC `143,882/899,500 (16.00%) -> 105,762/899,500 (11.76%)`; regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`48` unit tests + all non-timing integration tests).
- **C semicolon-less macro call statements flush across intervening `#...` preprocessor directives (`src/parser.rs`, `c` — closed 2026-12-07)**:
  - **The reproduction**: 9 files in `corpus45-large/c` (`fdede399-mbstring.c`, `f4f0b330-winuser.h`, `db2faa70-wingdi.h`, `59e02ccd-setupapi.h`, `512d11b3-winspool.h`, `2e6b35e4-cfgmgr32.h`, `fc717ca4-winsock2.h`, `c3d8575a-mmeapi.h`, `999018c3-stdio_s.h`) plus `2fbc0065-bignum.c:52`. `Parser::on_newline` already flushes an uppercase `NAME(...)` macro call when `Parser::next_starts_with_name` sees a following declaration, but stopped at `#endif`/`#define`/`#ifdef`, keeping the macro call open across directives so it swallowed the next declaration or assignment onto the macro's line.
  - **The reading that won**: skip `#...` preprocessor directive lines (including `\` continuations) inside `Parser::next_starts_with_name` before testing whether the next real code line starts with an identifier. Covered by unit test `c_macro_call_flushes_across_preprocessor_directives`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/c` `.c`/`.h` `files=60/1425 (4.21%) -> 51/1425 (3.58%)` (`-9` files, `0` regressions; `359 -> 337` rows), LOC `172,128/3,947,185 (4.36%) -> 145,498/3,947,185 (3.69%)`; `/tmp/opencode/lean/corpus45/c` `.c`/`.h` `files=0/1847 (0.00%)` unchanged (`0/303,010 = 0.00%` LOC); regression checks unchanged (`cpp-norm=0/316`, `cpp-large=5` rows, `awk=2`, `solidity=3`); release test suite green (`49` unit tests + all non-timing integration tests).
- **PHP `augment_php_r2` emits 4-element `["c", slot_idx, receiver, args]` call JSON instead of malformed 3-element `["c", receiver, args]` (`src/deep_facts/mod.rs`, `php` — closed 2026-12-07)**:
  - **The reproduction**: `php-src/ext/fileinfo/create_data_file.php:41,44,46` (`$chunks = str_split($dta, CHUNK_SIZE);`, `echo ... count($chunks) ...;`, `echo ... strtr($chunk, $map) ...;`) and `php-src/ext/mbstring/ucgendat/ucgendat.php:252,255,260,263,269,272,275` (`$data->addPropRange(...)`, `$data->addProp(...)`, `$data->addCaseMapping(...)`). `augment_php_r2`'s `extract_php_val` omitted the `<call_idx>` slot in all four `["c", ...]` forms, so the parser silently dropped every emitted call node.
  - **The reading that won**: reuse (or reserve) each symbol's `<slot>` call index in `augment_php_r2` and pass `slot_idx[si]` per target symbol into `["c", sidx, recv, args]`.
  - **Measured**: `/tmp/opencode/lean/corpus45/php` `.php` `files=6/2000 (0.30%) -> 5/2000 (0.25%)` (`-1` file, `0` regressions; PHP rows `15 -> 6`, clearing all 3 rows in `create_data_file.php` and all 7 `parseUnicodeData` rows in `ucgendat.php`, surfacing 1 downstream line-313 row), LOC `2,006/304,391 (0.66%) -> 1,957/304,391 (0.64%)`; `/tmp/opencode/lean/corpus45-large/php` `.php` `files=0/70 (0.00%)` unchanged (`0/102,719 = 0.00%` LOC); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`49` unit tests + all non-timing integration tests).
- **Perl bareword `use`/`require` imports stop before `qw(...)` lists and statement modifiers (`src/parser.rs`, `perl` — closed 2026-12-07)**:
  - **The reproduction**: `b2c040eb-DBD.pm:3294` (`3,497` LOC, `require DBI unless $is_dbi;` glued into `import DBIunlessis_dbi`) and `2cb5b4ea-perl5db.pl:636` (`10,433` LOC, `use vars qw(\n ... \n);` emitted `import qw(\n ... \n) alias vars`). `Parser::path_import` treated any `Kind::Str` token in `use`/`require` (including `qw(...)`) as a quoted module path even when a bareword module name came first, and concatenated adjacent identifiers without an intervening `::`.
  - **The reading that won**: when `self.lang.tag == "PL"` and the first token after `use`/`require` is `Kind::Ident`, bypass the quoted-string branch and stop collecting the bareword module path at the first identifier not preceded by `::`. Covered by unit test `perl_bareword_use_and_require_stop_before_qw_and_modifiers`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/perl` `.pl`/`.pm`/`.t` `files=3/109 (2.75%) -> 2/109 (1.83%)` (`-1` file, `0` regressions; `4 -> 3` rows, `DBD.pm` cleared and `perl5db.pl` cleared its `import qw(` loss to reveal `symbol lock line 880`), LOC `14,886/268,766 (5.54%) -> 11,389/268,766 (4.24%)`; `/tmp/opencode/lean/corpus45/perl` `.pl`/`.pm`/`.t` `files=3/295 (1.02%)` unchanged (`11,612/159,312 = 7.29%` LOC, `3` Perl rows); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`50` unit tests + all non-timing integration tests).
- **Kotlin `supertypes` lists emit an `x` event on the supertype list's own line (`src/deep_facts/mod.rs`, `kotlin` — closed 2026-12-07)**:
  - **The reproduction**: `KotlinJsIrTarget.kt:55` (`435` LOC, `KotlinTargetWithBinaries<...>(project, platformType), ...`), `ApplicationPlugin.kt:58` (`331` LOC, `> : Plugin<TPipeline, TConfiguration, TPlugin>`), `AbstractCoroutineContextElementTest.kt:43` (`173` LOC), `ContinuationInterceptorKeyTest.kt:18` (`134` LOC), and `xcprojPackageProductMembers.kt:25` (`25` LOC). When a Kotlin class, interface, object, or companion object places its `: SuperType<T>(args)` list on a continuation line, the lexer closes the header at `:`/`>` and emits the supertype list on its own line, whereas `java_header_event` stamped everything on the declaration's opening line and `superclass_constructor` emitted no `x` event.
  - **The reading that won**: add a `"supertypes" if self.is_kotlin()` arm in `Walker::enter` that formats each `superclass_constructor` via `self.form` and each supertype via `self.decl_value`, emitting a single `x` event (tuple when > 1 supertype) on `self.line(id)`.
  - **Measured**: `/tmp/opencode/lean/corpus45/kotlin` `.kt`/`.kts` `files=31/7984 (0.39%) -> 26/7984 (0.33%)` (`-5` files, `0` regressions; `51 -> 46` rows), LOC `7,084/927,541 (0.76%) -> 5,986/927,541 (0.65%)`; `/tmp/opencode/lean/corpus45-large/kotlin` `.kt`/`.kts` `files=1/158 (0.63%)` unchanged (`1,076/252,968 = 0.43%` LOC, `1` row); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`50` unit tests + all non-timing integration tests).
- **Ruby `do |params|` closing `|` ends the block header and balanced inline `do ... end` blocks no longer leak frames (`src/parser.rs`, `ruby` — closed 2026-12-07)**:
  - **The reproduction**: 15 files in `corpus45-large/ruby` (`to_sql_test.rb`, `settings.rb`, `belongs_to_associations_test.rb`, `optparse.rb` x2, `query_cache_test.rb`, `finder_test.rb`, `resolv.rb`, `config_file.rb`, `cli.rb`, `specification.rb`, `insert_all_test.rb`, `postgresql_adapter.rb`, `connection_pool_test.rb`, `transactions_test.rb`) and 22 files in `corpus45/ruby`. In `Parser::on_newline`, `operator_continues` treated the closing `|` (or `||`) of Ruby `do |k, v|` / `{ |k, v|` block parameter lists like a trailing bitwise-OR operator, merging the body's first statement onto the `do` header line and failing to open a `Plain` frame for `do`. Extending `balanced_in_stmt` in `Parser::end_block_statement` to `"RB"` (ignoring named `.`/`&.`/`::`/`:` keywords and same-line postfix `if`/`unless`/`while`/`until` modifiers) prevents balanced inline blocks such as `fileutils.rb`'s `wrap_traverse(proc do |ent| ... if ... end, ...)` from opening an unclosed `Plain` frame.
  - **The reading that won**: add `ruby_block_params_close` in `Parser::on_newline` and extend `balanced_in_stmt` in `Parser::end_block_statement` to `matches!(self.lang.tag, "LUA" | "RB")` with Ruby postfix-modifier filtering. Covered by unit test `ruby_do_block_params_end_the_header_line`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/ruby` `.rb`/`.rake`/`.gemspec` `files=24/105 (22.86%) -> 9/105 (8.57%)` (`-15` files, `0` regressions; `117 -> 38` rows), LOC `42,554/174,357 (24.41%) -> 15,008/174,357 (8.61%)`; `/tmp/opencode/lean/corpus45/ruby` `.rb`/`.rake`/`.gemspec` `files=39/1836 (2.12%) -> 19/1836 (1.03%)` (`-20` net files, `22` fixed, `2` unmasked tiny files `attribute_methods/read.rb` and `schema_loading_test.rb` totaling 295 LOC; `148 -> 65` rows), LOC `47,740/399,434 (11.95%) -> 17,814/399,434 (4.46%)`; regression checks unchanged (`lua-norm=0/606`, `lua-large=11/79`, `awk=2`, `solidity=3`); release test suite green (`51` unit tests + all non-timing integration tests).
- **Lua grammar accepts `;` as an `empty_statement` inside blocks (`crates/deep-grammars/src/batch_d/lua.rs`, `lua` — closed 2026-12-07)**:
  - **The reproduction**: `81f69e98-dasm_arm64.lua:81` (`1,249` LOC), `b7888951-dasm_mips.lua:82` (`1,182` LOC), `fc6d0efa-dasm_arm.lua:79` (`1,126` LOC) — all `if nn == 0 then nn = 1; actlist[0] = map_action.STOP end` inside `writeactions` — plus `95540850-dasm_x86.lua:536,560,563,567,568` inside `wputop` (`if reg < 0 then reg = 0; vreg = vex.v.vreg end`, `wputb(...); rex = 0; psz = 2`). `lex_lua` produced `SEMI = ";"`, but `_statement` had no `;` alternative, so `block: _statement*` terminated early on every `;`, breaking `if_statement` and prematurely closing the enclosing `function_body`.
  - **The reading that won**: add `empty_statement: ";"` to `_statement` in `crates/deep-grammars/src/batch_d/lua.rs`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/lua` `.lua` `files=11/79 (13.92%) -> 8/79 (10.13%)` (`-3` files, `0` regressions; `dasm_arm64.lua`, `dasm_mips.lua`, and `dasm_arm.lua` cleared and `dasm_x86.lua` cleared all 5 `wputop` rows to uncover downstream lexer frame-leak rows in `wputmrmsib`), LOC `14,901/127,517 (11.69%) -> 11,344/127,517 (8.90%)`; `/tmp/opencode/lean/corpus45/lua` `.lua` `files=0/606 (0.00%)` unchanged (`0/114,671 = 0.00%` LOC); regression checks unchanged (`awk=2`, `solidity=3`); release test suite green (`51` unit tests + `deep-grammars` Lua tests + all non-timing integration tests).
- **Java `normalize_java_calls` remaps `["c", idx, ...]` event call indices when deduplicating calls (`src/deep_facts/java.rs`, `java` — closed 2026-12-07)**:
  - **The reproduction**: 263 files in `corpus45-large/java` (`OCSPResponse.java:883`, `FileChannelImpl.java:216,223,225`, `URICertStore.java:307-360`, `ProxyGeneratorAdapter.java:602-626`, etc.) and 509 files in `corpus45/java`. Commit `00a1327b` normalized `this.` -> `self.` and called `symbol.calls.retain(...)` to drop duplicate `(path, line)` call rows, compacting `symbol.calls` without updating the call indices already serialized inside `symbol.events`; out-of-bounds `calls.get(id)` returned `None`, causing `shape_at` to collapse `c(recv; [args])` to `recv` (or `0`).
  - **The reading that won**: record the `old_idx -> kept_idx` mapping while deduplicating `symbol.calls` in `Walker::normalize_java_calls`, and rewrite `["c", idx, ...]` indices outside JSON string literals in `symbol.events` via `remap_event_call_indices`.
  - **Measured**: `/tmp/opencode/lean/corpus45/java` `.java` `files=560/4423 (12.66%) -> 51/4423 (1.15%)` (`-509` files, `0` regressions; `1,364 -> 65` Java rows), LOC `553,383/1,424,872 (38.84%) -> 88,634/1,424,872 (6.22%)`; `/tmp/opencode/lean/corpus45-large/java` `.java` `files=299/514 (58.17%) -> 36/514 (7.00%)` (`-263` files, `0` regressions; `910 -> 43` rows), LOC `612,953/900,005 (68.11%) -> 105,798/900,005 (11.76%)`; regression checks unchanged (`awk=2`, `solidity=3`); `cargo test --features "deep parser" --test facts_go_java` green (`233/233`).
- **Go calls on `type_assertion_expression` (`f.(func(...))(...)`) walk the asserted callee expression (`src/deep_facts/go.rs`, `go` — closed 2026-12-07)**:
  - **The reproduction**: 8 files cleared in `corpus45/go` (`host.go:169,171`, `issue22175/main.go:22`, `issue22295.pkg/main.go:24`, `issue24351/main.go:19`, `issue25756/main.go:40`, `issue44956/main.go:43`, `method3/main.go:29`, `coro.go:70`) plus `reflect/all_test.go:2291` (`fv.Interface().(func(int) int)(26)`) and `reflectlite/all_test.go:824` (`ToInterface(v).(func(int) int)(j)`). `Walker::decl_value`'s Go non-identifier callee merge list omitted `"type_assertion_expression"`, leaving both inner receiver calls (`fv.Interface`, `ToInterface`, `h.Value`) unwalked and the asserted expression's value as constant `0`.
  - **The reading that won**: add `"type_assertion_expression"` to the Go `call_expression` callee-merge match in `src/deep_facts/go.rs`.
  - **Measured**: `/tmp/opencode/lean/corpus45/go` `.go` `files=57/11812 (0.48%) -> 49/11812 (0.41%)` (`-8` files, `0` regressions; `73 -> 64` Go rows), LOC `68,720/4,522,313 (1.52%) -> 68,143/4,522,313 (1.51%)`; `/tmp/opencode/lean/corpus45-large/go` `.go` `files=25/1174 (2.13%)` unchanged (`60,413/2,457,144 = 2.46%` LOC, `0` regressions; `reflect/all_test.go` and `reflectlite/all_test.go` cleared their `call` losses to uncover downstream `event` rows); regression checks unchanged (`awk=2`, `solidity=3`); `cargo test --features "deep parser" --test facts_go_keywords --test facts_go_java` green.
- **C `c_field_events` folds multi-line `struct_body` member declaration names onto the declaration's opening line (`src/deep_facts/c_family.rs`, `c` — closed 2026-12-07)**:
  - **The reproduction**: 8 files in `corpus45-large/c` (`2f6a9ce5-perf_event.h:417,530,639,1302,1319,1452`, `853fd819-tcp_bbr.h:70,77,190,530,...`, `98dcad12-vmm.h:577,...`, `bd3dd761-lfs.h:1010`, `e0f433fe-asound.h:394`, `8937527f-conversions.c:88`, `1f7e654d-cpu_sup.c:68`, `8fd02b42-gd_interpolation.c:126`). Multi-line `;`-terminated C struct field lists (`__u64 disabled : 1,\n inherit : 1, ...;`, `zend_llist keys,\n allocations;`, `unsigned long long\n user, ...;`) are read by the lexer as a single `x` event on the opening line, whereas `c_field_events` only grouped leaf names line-by-line, omitting continuation declarators from the opening line's event.
  - **The reading that won**: when `self.kind(body) == "struct_body"`, scan each direct `user_struct_declaration` and `;`-terminated `declaration_specifiers` run that spans multiple lines and contains no nested `struct_body`/`enum_body`, folding all of its `c_words_of` names onto `start_line` in `by_line`. Covered by unit test `a_multiline_struct_field_list_keeps_every_declarator_on_its_first_line`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/c` `.c`/`.h` `files=51/1425 (3.58%) -> 43/1425 (3.02%)` (`-8` files, `0` regressions; `337 -> 307` rows), LOC `145,540/3,948,418 (3.69%) -> 135,239/3,948,418 (3.43%)`; `/tmp/opencode/lean/corpus45/c` `.c`/`.h` `files=0/1847 (0.00%)` unchanged (`0/304,857 = 0.00%` LOC); regression checks unchanged (`cpp-norm=0/316`, `awk=2`, `solidity=3`); `cargo test --features "deep parser" --test facts_c_family_fixtures` green (`298/298`).
- **Kotlin grammar allows top-level control statements in `.kts` scripts (`crates/deep-grammars/src/batch_a/kotlin.rs`, `kotlin` — closed 2026-12-07)**:
  - **The reproduction**: `23bf4f01-settings.gradle.kts` (`1,077` LOC, the only remaining failing file in `corpus45-large/kotlin`: top-level `if (buildProperties.isKotlinNativeEnabled.get()) { project(...).projectDir = File(...) }`), `kotlin/libraries/reflect/build.gradle.kts:108-110` (`355` LOC), and `kotlin/libraries/kotlin.test/js/it/build.gradle.kts:55-88` (`114` LOC). `_top` in `batch_a/kotlin.rs` accepted script expression statements but omitted `if_statement`, `for_statement`, `while_statement`, `when_statement`, and `try_statement`, throwing top-level `if (...) { ... }` blocks in Gradle `.kts` scripts into error recovery and dropping all assignments and var bindings inside them.
  - **The reading that won**: add `if_statement | for_statement | while_statement | when_statement | try_statement` to `_top` in `crates/deep-grammars/src/batch_a/kotlin.rs`. Covered by unit test `script_top_level_control_statements_parse_cleanly`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/kotlin` `.kt`/`.kts` `files=1/158 (0.63%) -> 0/158 (0.00%)` (`-1` file, `0` regressions; `1 -> 0` row), LOC `1,077/253,122 (0.43%) -> 0/253,122 (0.00%)`; `/tmp/opencode/lean/corpus45/kotlin` `.kt`/`.kts` `files=26/7984 (0.33%) -> 23/7984 (0.29%)` (`-3` files, `0` regressions; `46 -> 28` rows), LOC `6,012/933,772 (0.64%) -> 4,466/933,772 (0.48%)`; regression checks unchanged (`awk=2`, `solidity=3`); `cargo test -p deep-grammars -- kotlin` green (`13/13`).
- **PHP `variable_name` leaves are values, not layout, in `Walker::is_layout` (`src/deep_facts/mod.rs`, `php` — closed 2026-12-07)**:
  - **The reproduction**: `php-src/ext/mbstring/libmbfl/mbfl/generate_name_perfect_hash_table.php:7,13` (`preg_match($pattern, $file_content, $matches);` and `array_pop($array);` both emitted `c(0;[])`) and `php-src/ext/mbstring/ucgendat/ucgendat.php:313` (`array_merge([$code], $foldCodes)` emitted `c(0;[0])`). Because PHP variable tokens (`variable_name`) start with `$`, `Walker::is_layout` classified them as punctuation/layout and skipped them in `arguments()` and `array_literal` before `form()` could format them.
  - **The reading that won**: return `false` from `Walker::is_layout` when `self.facts.tag == "PHP" && self.kind(id) == "variable_name"`.
  - **Measured**: `/tmp/opencode/lean/corpus45/php` `.php` `files=5/1575 (0.32%) -> 4/1575 (0.25%)` (`-1` file, `0` regressions; `6 -> 4` PHP rows, clearing `generate_name_perfect_hash_table.php` and clearing `ucgendat.php:313` to uncover line 517), LOC `1,962/285,710 (0.69%) -> 1,849/285,710 (0.65%)`; `/tmp/opencode/lean/corpus45-large/php` `.php` `files=0/70 (0.00%)` unchanged (`0/102,788 = 0.00%` LOC); regression checks unchanged (`awk=2`, `solidity=3`); `cargo test --features "deep parser" --test languages` green.
  - **Since 2026-12-28**: the passes over the text of a PHP file are gone, this one and `augment_php_r2` with them. It is cut into tokens by `crates/deep-grammars/src/batch_b/php_scan.rs` and `php_tokens.rs`, and read by `src/parser/php.rs` and `src/deep_facts/php.rs` into one tree. The state is in `docs/php-remaining-classes.md`.
- **Java `java_declaration` finds the first `variable_declarator` with `=` in multi-declarator statements (`src/deep_facts/java.rs`, `java` — closed 2026-12-07)**:
  - **The reproduction**: 12 files in `corpus45-large/java` (`Pattern.java:1920` `int c, count = 0;`, `AstBuilder.java:1825` `ClassNode classNode, outerClass = this.classNodeStack.peek();`, `MetaClassImpl.java:4034`, `ObjectInputStream.java:3387`, `FdLibm.java:2817-2818`, `VerifierImpl.java:366,812`, `StackMapGenerator.java`, `LinkedBlockingDeque.java`, `LinkedBlockingQueue.java`, `DisabledAlgorithmConstraints.java`, `Inet6Address.java`, `IPAddressUtil.java`) plus `LambdaForm.java:1300`. `Walker::java_declaration` previously inspected only the first `variable_declarator` child and bailed to `decl_statement` whenever it had no `=`, missing the assignment event that `java_targets` and the lexer emit for `Type a, b = expr;`.
  - **The reading that won**: scan `children` in `Walker::java_declaration` for the first `variable_declarator` containing `"="`, and append only `variable_declarator` siblings after that declarator to `values`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/java` `.java` `files=36/514 (7.00%) -> 24/514 (4.67%)` (`-12` files, `0` regressions; `43 -> 29` rows), LOC `105,762/899,491 (11.76%) -> 72,152/899,491 (8.02%)`; `/tmp/opencode/lean/corpus45/java` `.java` `files=51/4423 (1.15%) -> 41/4423 (0.93%)` (`-10` files, `0` regressions; `65 -> 53` Java rows), LOC `88,583/1,420,449 (6.24%) -> 65,470/1,420,449 (4.61%)`; regression checks unchanged (`awk=2`, `solidity=3`); `cargo test --features "deep parser" --test facts_go_java` green (`235/235`).
- **Go rune escape literals (`\000`, `\uXXXX`, `\UXXXXXXXX`) lex as `Kind::Str` (`src/lexer.rs`, `go` — closed 2026-12-07)**:
  - **The reproduction**: 6 files in `corpus45/go` (`carchive_test.go:108` `quote := '\000'`, `cshared_test.go:75`, `badsym_test.go:185`, `cc_test.go:177`, `scanner_test.go:412` `const BOM = '\uFEFF'`, `parse.go:2073-2074` `nextLo := '\u0000'`), 4 of which are also in `corpus45-large/go`. Because Go does not put `'` in `lang.quotes` and `Lexer::next` only handled `\xNN` and braced `\u{...}` inside single quotes, Go octal (`\000`) and unbraced Unicode (`\uXXXX`, `\UXXXXXXXX`) rune escapes left their closing `'` as a trailing `Kind::Op("'")`, causing `operator_continues` to merge the following statement onto the rune line.
  - **The reading that won**: recognize Go 3-digit octal (`\NNN`), 4-hex-digit (`\uNNNN`), and 8-hex-digit (`\UNNNNNNNN`) rune escapes inside `if byte == b'\''` when `self.lang.tag == "GO"`. Covered by unit test `go_rune_escape_literals_lex_as_strings`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/go` `.go` `files=25/1174 (2.13%) -> 21/1174 (1.79%)` (`-4` files, `0` regressions; `29 -> 24` rows), LOC `60,388/2,455,970 (2.46%) -> 54,818/2,455,970 (2.23%)`; `/tmp/opencode/lean/corpus45/go` `.go` `files=49/11812 (0.41%) -> 43/11812 (0.36%)` (`-6` files, `0` regressions; `64 -> 57` Go rows), LOC `68,094/4,510,501 (1.51%) -> 61,637/4,510,501 (1.37%)`; regression checks unchanged (`awk=2`, `solidity=3`); `cargo test --features "deep parser" --test facts_go_keywords --test facts_go_java` green (`301/301`).
- **C top-level semicolon-less macro statements flush across blank lines and preprocessor directives (`src/parser.rs`, `c` — closed 2026-12-07)**:
  - **The reproduction**: 11 files in `corpus45-large/c` (`2fbc0065-bignum.c:5468` `COMPILER_WARNING_PUSH`, `b6800716-d2fixed_full_table.h:47` `_LIBCPP_BEGIN_NAMESPACE_STD`, `c4c46631-php_pcre.c:63` `PHPAPI ZEND_DECLARE_MODULE_GLOBALS(pcre)`, `6cb48c8c-unwind-dw2-fde.c:70` `hidden_proto (...)`, `894fdf29-utf8.h:270` `END_EXTERN_C`, and 6 glibc `libm_alias_*` files `e_j0f.c`, `e_j1f.c`, `e_j0l.c` x2, `e_j1l.c` x2). `Parser::macro_call_statement` previously matched only a single bare uppercase `NAME(...)` call, leaving prefixed macro calls, standalone `MACRO_NAME` lines, and lowercase top-level macro calls open so they absorbed the following declaration onto the macro's line.
  - **The reading that won**: track blank-line / `#...` directive separation in `Parser::next_starts_with_name_and_break`, extend `Parser::macro_call_statement` to accept ALL-CAPS-prefixed calls (`PREFIX NAME(...)`) plus blank/directive-separated top-level `MACRO_NAME` and lowercase `macro(...)` calls (excluding C keywords/attributes), and clear top-level flushes outside functions without emitting spurious calls. Covered by unit test `c_top_level_macro_statements_flush_across_blanks_and_directives`.
  - **Measured**: `/tmp/opencode/lean/corpus45-large/c` `.c`/`.h` `files=43/1425 (3.02%) -> 32/1425 (2.25%)` (`-11` files, `0` regressions; `307 -> 294` rows), LOC `135,196/3,946,993 (3.43%) -> 112,342/3,946,993 (2.85%)`; `/tmp/opencode/lean/corpus45/c` `.c`/`.h` `files=0/1847 (0.00%)` unchanged; regression checks unchanged (`cpp-norm=0/316` C++ rows, `cpp-large=5` rows, `awk=2`, `solidity=3`); `cargo test --features "deep parser" --test facts_c_family_fixtures` green (`302/302`).

## Lane bash (`lane/bash-fb`) Closures (2026-12-08)

- **A `$(` inside a double-quoted string closes its own quotes (`src/lexer.rs`, `bash` — closed 2026-12-08, commit `8cb2a969`)**:
  - **The reproduction**: `nvm.sh:1307` (`nvm_version` calls `_∞`), the `nvm` tree, and every file where a command substitution inside `"..."` carries an apostrophe inside its own inner string (`"$(printf '%s' x)"`): `scan_interpolated` handed the `$(` body to the plain string arm, so the inner `'` opened a runaway single quote that swallowed the rest of the file.
  - **The reading that won**: a new arm in `Lexer::scan_interpolated` gated on `interp == Interp::Dollar && lang.tag == "SH" && peek(1) == b'('` that advances past `$(` and balances the body with `balanced_expr(b'(', b')')` instead of string-scanning it. Covered by unit test `shell_command_substitution_inside_quotes_closes_its_own_quotes`.
  - **Measured**: the `nvm` directory's single loss (`call _∞ line 1307 in nvm_version`) goes to `0`; no other language's rows moved.
- **A subscripted name on the left of `=` is an assignment (`src/deep_facts/mod.rs`, `bash` — closed 2026-12-08, commit `8ab1a36f`)**:
  - **The reproduction**: `ohmyzsh/plugins/zsh-syntax-highlighting/highlighters/brackets/brackets-highlighter.zsh:86-92` (`levelpos[$pos]=$((++level))`, `lastoflevel[$level]=$pos`), `main-highlighter.zsh` (1,747 LOC), `git.plugin.zsh` (1,724 LOC), plus `wd`, `git-prompt`, `grunt`, `ssh-agent`, `rvm`, `xcode`. The grammar splits `arr[i]=v` into `word "arr["`, the index, and `word "]=v"`, so `simple_command` read the whole line as a call of the enclosing symbol and the one-pass lexer's assignment had no counterpart — every later event on those lines then failed pairing.
  - **The reading that won**: `Walker::sh_subscript_assignment` (called first in the `"simple_command" if facts.tag == "SH"` arm) recognises a `word` ending in `[`, finds the matching `]`, and reads the `name` before `[` and the `=value` after `]` as one assignment, emitting `["a", line, [name], value, 0]` with the same value shape the lexer writes. Covered by `tests/facts_shell_subscript.rs` (`a_subscripted_assignment_is_an_assignment`, `a_subscripted_assignment_inside_a_case_arm_keeps_its_value`).
  - **Measured**: `/tmp/opencode/v3` `4 -> 0` losses, `/tmp/opencode/s2` `5 -> 0`, the real `brackets-highlighter.zsh` `-> 0`; on the lane corpus every Oh My Zsh file that fell back on this shape cleared, and the measured dump fell from `61` rows to `36` (see the open shapes below).
- **An arithmetic expansion is a `case` pattern word (`crates/deep-grammars/src/batch_d/shell.rs`, `bash` — closed 2026-12-08)**:
  - **The reproduction**: `ohmyzsh/plugins/gitfast/git-completion.bash:1357` and `:1774` — `case "$cword" in` / `$((__git_cmd_idx+1)))`. `case_word`/`_word_piece` did not list `arithmetic`, so the `$((` opened an arithmetic command and the pattern's own `)` closed the wrong bracket; the case clause (and everything after it, to `esac`) landed in one `ERROR` region, which is why the file reported losses on lines far away from the real defect (`git-completion.bash:285,569,791,991,1005,1031`, each paired to `line 1`).
  - **The reading that won**: `arithmetic` and `process_substitution` added to `_word_piece` and `_word`. Covered by `an_arithmetic_expansion_is_a_case_pattern`.
  - **Measured**: `git-completion.bash` error nodes `9 -> 0`, deep recoveries `4 -> 0`; the lane corpus goes from `51` loss rows over `24` files to `46` rows over `24` files (`13,844/313,523 = 4.42%` LOC, `24/1952 = 1.23%` file%), so the fix removes rows but no file — the six `git-completion` rows that remain are reader disagreements, not recovery.
- **A newline inside `[[ … ]]` is space (`crates/deep-grammars/src/batch_d/shell.rs`, `bash` — closed 2026-12-08)**:
  - **The reproduction**: `ohmyzsh/plugins/z/z.plugin.zsh:188-190`, `kubernetes/hack/local-up-cluster.sh`, and every long `[[ a ||` / `b ]]` wrap in the corpus. `_test_item` had no `NEWLINE`, so the second line of the condition ended the expression and the `]]` never matched.
  - **The reading that won**: `NEWLINE` added to `_test_item`. Covered by `a_newline_inside_a_test_expression_is_space`.
  - **Measured**: `z.plugin.zsh` losses `9 -> 1`, error nodes `7 -> 4` at lines 1, 188, 189 (a zsh-only `##` glob remains, out of scope).
- **Rejected: a one-item-per-line array and `function name(){` (`crates/deep-grammars/src/batch_d/shell.rs`, `bash` — measured and dropped 2026-12-08)**:
  - **The shapes**: `local-up-cluster.sh:649,943` (`authorizer_args+=(` with one flag per line, `)` on its own line) and `:862,876,903,921` (`function wait_node_csr() {`, `function wait_node_ready(){`). Both are real grammar gaps: `array: "(" (_nl _array_item)* _nl ")"` cannot match a `NEWLINE` directly before the closer (`a=( "x" "y" )` parses, `a=("x"\n)` does not), and the lexer hands `function_definition` a `FUNCTION_NAME` when the name is written with `()`, so its `_name: WORD` came out `MISSING`.
  - **The two readings, and why neither shipped**: `array: "(" _nl (_array_item _nl)* ")"` and `function_definition: "function" (_name | FUNCTION_NAME) [empty_parens] _terminator* _compound` both clear the error nodes they target (`local-up-cluster.sh` `21 -> 0` and `7 -> 0`), and neither moves a single loss in that file. But on the lane corpus the tree change flips three Oh My Zsh files from `lexer` to `deep:more` — `battery/battery.plugin.zsh`, `chruby/chruby.plugin.zsh`, `dirhistory/dirhistory.plugin.zsh` — and each then reports one loss it did not report before. Measured with each hunk alone and with both: `24 fallback files -> 27`, `13,844 -> 14,414` LOC, so the pair is a regression against the only metric this lane is judged by. The array change alone was tested first (`27`), then the function change on top of it; removing the function change returns all three files to `0`. A CST that reads more is not the same as a record that agrees more.
  - **Where the fix belongs**: in the deep-facts reader for those three shapes, not in the grammar. `dirhistory.plugin.zsh:25-26` (`dirhistory_past[$#dirhistory_past]=()`) is the subscript-assignment shape already handled in `Walker::sh_subscript_assignment`; `chruby.plugin.zsh:21` (`source /usr/local/share/chruby/chruby.sh`) reports an import the lexer does not write; `battery.plugin.zsh:69` (`echo "${watts}${BATTERY_CHARGING-⚡️}"`) is a value-shape disagreement inside the one event. Opening the grammar without fixing those turns a silent file into a reported one.
- **The "comment lines change the losses" evidence in the previous revision of this document was an artefact, not a pairing fault**: `/tmp/opencode/h4` was `sed -n '190,206p' | grep -v '^#'`, and line 190 of `z.plugin.zsh` is the *third line of a multi-line `if [[ … ||` condition*, so the slice began mid-statement (`deep_errors=1`) and the reported rows came from recovery, not from comments. The same is true of the prefix bisections: every non-zero prefix below line 148 ended inside a function body or on a bare `}`. Slicing a shell file at an arbitrary line is not a neutral mutation — the real defects were the four grammar shapes above, each of which is reproducible in a five-line file.
  - **Not bash, excluded**: `docker/hack/make/.go-autogen.ps1` is PowerShell that sits under the bash corpus root; it is counted as a bash fallback but cannot be fixed from this lane.

- **Clojure corpus carries two Java sources this lane cannot read (`clojure/src/jvm/clojure/lang/Compiler.java`, `LockingTransaction.java`, `java` — open 2026-12-08)**:
  - **The reproduction**: the clojure corpus root (`/home/roni/Roni_workspace/research/corpora/corpus-lanes/clojure`, 405 files) contains the JVM half of Clojure itself; `corpus-lanes/clojure/src/jvm/clojure/lang/Compiler.java` (9,150 lines) and `LockingTransaction.java` fall back under tag `JAVA`, not `CLJ`, so they were counted in the clojure lane's 10 baseline fallback files.
  - **Why it is not fixed here**: they need Java reader work (the `java_declaration`/`java_targets` side of `src/deep_facts/java.rs`), which is another lane's ownership; a Clojure-lane patch cannot move them without changing Java behaviour for every Java corpus.
  - **What is left**: take them to the java lane with the loss rows from `RG_LOSSES=1 RG_AUDIT=1 rust-graph build <corpus> --no-cache`; if they clear there, the clojure corpus's fallback file count drops by 2 without any CLJ change.
- **Clojure docstrings were read as line-bounded strings (`src/lexer.rs`, `clj` — closed 2026-12-08)**:
  - **The reproduction**: `clojure/src/clj/clojure/string.clj` (`replace`, a `defn` whose docstring quotes `(clojure.string/replace s match replacement)` in prose), `core.clj`, `gvec.clj`, `test.clj`. Because `Lexer::string` ended a Clojure string at the newline, the `(`/`[` inside the docstring prose were read as code, the enclosing `defn` never closed, and the one-pass reader attributed every following form's names to that one line; the deep reader tracks strings across lines, so the two values could not agree and the whole file fell back.
  - **The reading that won**: add `self.lang.tag == "CLJ"` to the `multi_line` test in `Lexer::string`, so a Clojure string is read to its closing quote whatever lines it spans. Covered by unit test `clojure_docstrings_hold_no_identifiers_or_brackets`, which asserts the docstring contributes no identifier and no bracket to the token stream.
  - **Measured**: the corpus root changes between runs (`/home/roni/Roni_workspace/research/corpora/corpus-lanes/clojure` alternated between 312,240 and 209,140 weighted LOC with the same 405 files), so the before/after pair is only comparable inside one run and is recorded in the lane report, not here.
- **Clojure event values: a long form's CST name list is truncated and the comparison is structural (`src/deep_facts/mod.rs`, `clj` — open 2026-12-08)**:
  - **The reproduction**: `clojure/src/clj/clojure/core.clj:4537` (`(defn ^:private destmap*`, 179 lines) and `clojurescript/src/main/cljs/cljs/core.cljs:5739,6938,7422` (`deftype PersistentVector` and friends, 500-900 lines). Standalone repro: lines 4537-4716 of `core.clj` copied into one `.clj` file still falls back; deleting the `^:private` from its head makes the loss disappear, so the trigger is the `(defn ^Type name ...)` branch of `augment_clojure_r34` (A1) that writes one flat `["m",[names]]` event for the whole form.
  - **What was tried**: raising every `collect_form(idx, N)` bound in `augment_clojure_r34` (A1 60, A2 80, A3 120, A4 200, A8 60) to `lines_v.len()`. It did **not** move the loss (`want 57 / found 178`, still missing `b->k`, `mm`, `some-vals`), and it turned a 2-minute corpus sweep into a >15-minute one, so it was reverted. The flat list the comparison reads is therefore not the one A1's `collect_form` produces, and the two tokenisers disagree on `>`, `#` and `.` (`extract_clj_syms` reads `b->k`, the record the guard compares carries `b-` and `k`).
  - **What is left**: find the pass that actually emits the whole-form flat event for `deftype`/`defn ^`, align its identifier set with the lexer's, then bound its scan by the symbol's `end_line` instead of a line count. Until then `core.clj` (7,577 LOC) and `core.cljs` (11,391 LOC) stay in fallback and dominate the clojure LOC rate.
- **Clojure docstring prose still reaches the CST's flat name list, but no longer decides the pairing (`src/deep_facts/mod.rs`, `clj` — open 2026-12-08)**:
  - **The reproduction**: `clojurescript/src/main/cljs/cljs/test.cljs:9` (the `(ns ...)` value carried `n:Stuart`, `n:Sierra`, `n:with`, `n:contributions`, ... instead of `m:[:author 0 :doc 0]`), `cljs/core.cljs:5739/6938/7422` (`deftype` docstrings), reduced to `(ns demo.core "A demo; with a semicolon ... and prose ..." (:require ...))`.
  - **What was fixed**: the quote state is now carried across lines when a line is scanned for a `;` comment, so a multi-line docstring is no longer cut at its first semicolon (which dropped its closing quote and let `extract_clj_syms` read the prose as names), and the deep `ns` detector accepts a plain `(ns name "docstring" ...)` instead of only the `(ns ^meta` shape. Covered by test `a_clojure_docstring_contributes_no_symbol_names`: the fixture now parses `deep` with `fallbacks 0` and `path_choice deep:more`.
  - **What is left**: the same fixture's JSON still contains the prose words in a `["n","..."]` list, so some other collector (the token side of the CLJ program arm, not the `ns`/`deftype`/`deftest` block path in `deep_facts/mod.rs`) still names them. It no longer breaks the file, but it is the reason `cljs/core.cljs` and `cljs/test.cljs` keep large fallback LOC when they do fail.

- **Java creation dated to its argument list, and a variable named `var` keeps its members (`src/deep_facts/go.rs`, `src/expr.rs`, `java` — closed 2026-12-08)**:
  - **The reproduction**: `d9ab580f-Compiler.java` (`9,743` LOC). Row 1: `call IllegalArgumentException line 7248 in emit` — `throw new IllegalArgumentException` / `//` comment lines / `(...)`; the lexer files a call on the line of its `(` and the CST dated the creation to the type name, more than the guard's ±1 line away. Row 2, surfaced once row 1 cleared: `emitValue` line 5418 `gen.push(var.ns.name.toString())` after `Var var = (Var) value;` — the lexer's `NOISE` list dropped `var` as a keyword, wanted `ns.name` against the CST's `var.ns.name`.
  - **The reading that won**: `Walker::call_line` dates a Java `object_creation_expression` to its `argument_list`; in `Lexer` the Java noise test no longer skips `var` when a `.` follows (`var` is a reserved type name, not a keyword). Covered by `a_java_creation_is_dated_to_its_argument_list` (`tests/facts_go_java.rs`) and `a_java_variable_named_var_keeps_its_members` (`src/expr.rs`).
  - **Measured**: `/tmp/opencode/lean/corpus45-large/java` (80 files on this box, not the 514 of Dec 7) `files=3/82 (3.66%) -> 2/82 (2.44%)`, LOC `15,495/164,864 (9.40%) -> 6,849/164,917 (4.15%)`, rows `3 -> 2` (remaining: `BigDecimal.java:548` `in.length` vs `length`, `UnicodeSetStringSpan.java:171` `stringsLength * (2)`); `awk=2`, `solidity=3` unchanged; `corpus45/java` is absent on this box so the normal weighting could not be re-measured; `cargo test --release --features "deep parser" --test facts_go_java --test languages` green (`236` + `4`).


- **Four Python files fall back on Python 2 print statements (`cpython/Lib/test/test_lib2to3/data`, `PY` — closed 2026-12-25)**:
  - **The reproduction**: `bom.py`, `crlf.py`, `different_encoding.py` and `false_encoding.py` each parse with 1-2 error nodes and fall back on the 1% recovery budget (they are 8-28 nodes long). Every error node is the missing token right after `print` (`print "hi"`, `print u'…'`, `print '#coding=0'`), and `python3 -c "ast.parse(open(f,'rb').read())"` rejects all four with `SyntaxError: Missing parentheses in call to 'print'`.
  - **Why it is not fixed here**: they are Python 2 sources kept as lib2to3 test data, so a Python 3 grammar must reject them; the UTF-8 BOM of `bom.py` and the CRLF line ends of `crlf.py` are read with no error node at all. The fallback is the guard's ratio on a tiny file, not a reader gap.
  - **What closed it**: `print` and `exec` in front of a name or a literal are statements (`print_statement` in `crates/deep-grammars/src/python.rs`), and names everywhere else. No Python 3 file writes either form, so nothing is given up. The rest of the Python state is in `docs/python-remaining-classes.md`.

- **C macros in the php-src sources (`crates/deep-grammars/src/batch_c/c_marks.rs`, `src/deep_facts/c_family.rs`, `src/parser.rs`, `c` — closed 2026-12-27)**:
  - **The reproduction**: 160 of the 161 fallbacks of `corpus45/php` were not PHP but 134 C, 23 C++, 2 shell and 1 Objective-C file (a C header by its content), the largest groups in `ext/uri/uriparser`, `ext/gd/libgd`, `ext/fileinfo/libmagic` and `ext/pcre/pcre2lib`. They hold `T(node) *next;`, `GUARD(x)` without its `;`, `UNUSED node *n`, `struct TAG(node) {` and `ALIGN_MEMBER(64, unsigned char secret[SIZE])`. The first tokens of a macro do not tell a statement from a type or a call.
  - **The reading that won**: `c_shape` pairs the brackets of a file and `c_marks` judges each word once by its neighbours, then puts a zero-width mark before it, as `cpp_shape` does for C++. No macro is known by name. In the lexer reader, `match`, `with`, `select` and `loop` are names in C, each condition of `if (a) if (b) {` is an event, and two macros on two lines declare no variable.
  - **Measured**: `corpus45/php` (3,414 files) `files=161 -> 2`, loss rows `84 -> 0`; `corpus45/objective-c` `78 -> 65`; `c` (`0`) and `cpp` (`1`) unchanged; no file of the four falls back that did not before. Files with error nodes in the C sources of the PHP tree `425 -> 139`.
  - **What is left**: `php-src/ext/skeleton/skeleton.c` and `php_skeleton.h` are templates with `%HEADER%` lines, which are not C. Read with error nodes but not lost: `foo_t const *p`, `NAME":text"`, `int *p SIZED(n);` in a struct, a table macro with unbalanced braces, `__asm {`, a macro argument that holds declarations and three or more macros in a row.
