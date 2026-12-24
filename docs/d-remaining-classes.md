# D: the remaining loss classes

State of 2026-12-24 on `corpus45/d` (435 `.d` files read): **0 D fallbacks**, 411 before.
One file of the directory still falls back, and it is no D file. 1 loss row over 1 file,
160 over 15 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/d --no-cache --frce-report

## What remains

| class | files | what it is |
| --- | ---: | --- |
| `CST_MISSING_KIND:call` (shell) | 1 | `bootstrap.sh`: the line reader takes the option `--retry 5` in an array for a call of `retry`. The CST has no such call and is right. |

## What the 411 were

- 397 had error nodes, 188,889 in all. The old grammar had no rule for contracts,
  template arguments, `version` and `static if` around declarations, functions without a
  name, or attributes in most of their places.
- 14 parsed well enough to be compared, and the two readers guessed names, calls and
  symbols from lines of the source, each in its own way.

D cannot be parsed one token at a time: `a * b;` declares `b` and `x = a * b;` multiplies,
`{` opens statements or fields, `this(a);` calls or declares. `d_tokens.rs` settles each by
what stands before it, or looks ahead once, and both readers start from its tokens. They
build one tree, and one writer records it.

## What the facts leave out

- Code in strings: `mixin("...")`, `q{...}` and `asm`.
- What stands in `__traits(...)`, `is(...)` and `typeof(...)`: the compiler asks about it,
  nothing runs.
- `a.f(b)` where `f` is a free function binds only if it is found by its path. That it may
  mean `f(a, b)` needs the type of `a`.
- `private` does not hide a name from the modules that import it. A program that compiles
  does not use one.
- `public:` in front of several imports does not make them public, `public import` does.

## Where the next attempt should start

At the types. A variable leads to the methods of its class only if the class stands in the
same file or is imported by name, not through `import a;`.
