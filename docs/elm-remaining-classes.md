# Elm: the remaining loss classes

State of 2026-12-25 on `corpus45/elm` (205 `.elm` files, 151 of them distinct): **0 fallbacks**,
14 before, and 0 loss rows, 22 before in 14 files. No file has an error node.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/elm --no-cache --frce-report

## What remains

Nothing in this folder. A file that a compiler refuses can still fall back: more than one
error node in a hundred is enough.

## What the 14 were

The shared line reader took types for calls and glued the names in them: `Time.Posix -> msg`
was read as `Time.Posix.msg`. It read the prose of a doc comment and the text between two
`"""` as code. The grammar was a list of words, and the walk of it guessed calls from the
text of each line.

`elm_scan.rs` now cuts a file into names, texts and operators, and `elm_tokens.rs` says what
each is where it stands and where the blocks of `let` and `of` open and close. Both readers
start from these tokens and build one tree. It is the tree of Haskell, and Haskell's writer
records it, so they write the same facts.

Of 19,419 calls in the `.elm` files 14,571 find their target. There were 86,586 before, most
of them types and functions at their own declaration. The distinct edges of the graph of the
folder are 14,713. They were 10,992, of which 5,476 are gone: types, annotations, patterns,
declarations, words of a doc comment, and `Dict.insert` taken for the `insert` of the same file.

## What the facts say

A type and a `type alias` are classes, and each constructor of a type is a function with a
parameter for each of its values. A `port` is a function without a body. `infix left 5 (|=) =
keeper` is a function that calls `keeper`. What `exposing` names is public.

`x |> f 1` and `f 1 <| x` are the call `f 1 x`; `f >> g` hands what `f` gives to `g`. A name
that is not bound here is a call without values. `model.user.name` is one name if `model` is
bound. In `(get model).inner` the call is kept and the field is not.

A module hands on nothing that it imports, and a name that it does not expose is not found
from outside. `import A as M` and `import B as M` share a name, and both are asked.

## What the facts leave out

- A type annotation: the names of its types, and what a function takes and gives.
- The modules that every file imports without saying so (`Basics`, `List`, `Maybe`, `String`
  and others). `List.map` is a call without a target unless the file imports `List`.
- `(+)`, `(::)` and `.name` as functions, and an operator of a package between two values:
  `a |. b` reads both and calls nothing.
- A function that a parameter or a record holds: `func x` and `input.onChange x` have no target.
- `Elm.Kernel.*`, which is JavaScript, and what a port leads to.
- The text of a shader.
- Of two files with the name of one module none is meant, unless one stands next to the file
  that imports it.

## Where the next attempt should start

At the imports that every file has. They matter only for a tree that holds `elm/core` itself:
`Resolver::haskell_module` could be asked for `Basics` and the others after all that the file
imports.
