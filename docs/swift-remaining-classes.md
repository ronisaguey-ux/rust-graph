# Swift: the remaining loss classes

State of 2026-12-25 on `corpus45/swift` (576 files read): **0 fallbacks**, 282 before.
On 1,388 files from elsewhere 0 fall back, 225 did. 0 loss rows on both; there were 0 and 85.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/swift --no-cache --frce-report

## What remains

No file of either set falls back or loses a fact. A damaged file still falls back when more
than one node in a hundred is an error: of 1,500 files made by cutting, splicing and noise
about 900 do.

## What the 282 were

All 282 had too many error nodes, 16,144 over 495 files. The old grammar had no rule for
common forms, each of which was enough to lose a small file: `get` and `set` with bodies,
`get async throws`, functions named by an operator, `[weak self] in`, typed closure heads,
`/regex/`, `if case`, `case a = 1`, `if #available`, `let a = if b { c }`, `~Copyable`.

The 0 loss rows said little. The old walk wrote a row with every name and call of the file
into every symbol, so nothing the line reader found could be missing from it. The facts of
the corpus were 755 MB and are 7.3 MB.

What a token is in Swift depends on what stands before it. A `<` compares or opens types, a
`/` divides or opens a regex, a `{` opens a block, a closure, accessors or the body of a
type, a line break ends a statement unless the next line goes on. `swift_tokens.rs` settles
each by the token before it, or looks ahead once, and both readers start from its tokens.
They build one tree, and one writer records it, so they write the same facts.

`.idle` and `State.idle` are references to the case now. Of the calls that find a target,
14,881 are distinct and 13,028 were: 4,381 are new and 2,528 are gone, nearly all of those
no calls (`#if os(...)`, `#available`, declarations read as calls).

## What the facts leave out

- Both sides of an `#if` are read, one after the other. Its condition is not.
- What a macro expands to. `#Preview { A() }` is a call of `Preview` with its closure.
- The values of the cases of an `enum`, and types: `as T`, `: T`, `<T>` name nothing.
- What a member of a `protocol` or a `public extension`, or a case of a `public enum`,
  inherits from it: only `public` or `open` on the declaration itself makes it public.
- `x.name` is a read of a field, though it may run a getter.

## Where the next attempt should start

At calls on objects without a type. `Box.shared.open()` finds no `open`, as the type of
`shared` is not followed. Then at `add_symbol`: it numbers symbols of one name by trying
each number, so 4,000 cases of one name on one line take seconds, in any language.
