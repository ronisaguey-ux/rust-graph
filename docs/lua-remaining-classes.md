# Lua: the remaining loss classes

State of 2026-12-25 on `corpus45/lua` (669 files, 606 of them `.lua`): no `.lua` file falls back,
6 before, and there are 0 loss rows, 6 before in 6 files. No `.lua` file has an error node; two
had 5.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/lua --no-cache --frce-report

241 Lua files from outside the corpus, which no rule was written for, went from 17 fallbacks and
9 loss rows to none, and from 24 files with error nodes to none.

## What remains

Three C files of the same folder fall back with `CST_DEGRADED`: `lua/lctype.h`, `lua/ljumptab.h`
and `lua/ltests.c`. They are the work of the C reader.

A `.lua` file that no Lua accepts can still fall back: more than one error node in a hundred is
enough.

## What the 6 were

`return require("a.b")("c")` calls what a module returns. The shared line reader had both calls
and the tree one. The same readers took a group that starts a line for a statement of its own,
lost `local x <const>`, and lost a call without parentheses in a table.

`lua_scan.rs` now cuts a file into names, texts and operators, and `lua_tokens.rs` says what each
is where it stands: whether a `{` is a table or an argument, whether an `=` belongs to a field.
Both readers start from these tokens and build one tree (`src/parser/lua_tree.rs`), and one writer
records it (`src/parser/lua_record.rs`), so they write the same facts.

There were 100,334 calls in the `.lua` files and 22,102 of them found a target, the same one up to
dozens of times. There are 17,479 now, each once, and 5,014 find one. The distinct edges went from
3,998 to 5,007. 272 are gone: a `local insert = table.insert` taken for a function of the file,
words in a text, functions at their own declaration, and `new` of a module that is not here.

## What the facts say

A table that functions are put into is a class. What the file returns is public: a table and its
functions, or one function. A table that is returned without a name is `default`, and one that
stands elsewhere without a name is `<anonymous>` with its line. `setmetatable(B, {__index = A})`,
`A:extend()` and `class("B", A)` give `B` the base `A`.

`require` is an import, also through `pcall`. `a.b.c` after `local a = require "m"` is looked up in
what `m` returns, through the modules that `m` hands on and the bases of its tables. `local q =
queue.new()` makes `q` an object of `queue`. A function without a name runs where it stands.

A module of one word is looked for above the file that requires it and in `src`, `lib` and `lua`:
`cjson` is not the `cjson.lua` of another package. If two functions of a file require different
modules under one name, a call that both could answer has no target.

## What the facts leave out

- Fields of globals that are put together at run time: `kong.db.services:select()`.
- `self.super.new(self)` and other tables that a table holds.
- A function that a parameter or a field holds, and a table that a function makes and returns.
- What a metatable does for operators, `__call` and `__index` functions.
- Labels and `goto`.
- What is in a text: `load("return f()")`.

## Where the next attempt should start

At what functions return. `local db = connect()` is an object of the table that `connect` hands
its metatable to, and only `new`, `init` and `create` are taken to do that now.
