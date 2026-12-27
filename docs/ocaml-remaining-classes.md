# OCaml: the remaining loss classes

State of 2026-12-27 on `corpus45/ocaml` (355 files): no file falls back, 4 before, and none has a
loss row, 6 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/ocaml --no-cache --frce-report

About 9,160 files from outside the corpus (base, dune, infer, irmin, merlin, ocamlformat, opam and
semgrep) had 755 fallbacks and 1,237 loss rows. Now 21 fall back and none has a loss row. The first
pass of the new readers over them left 42.

## What remains

The 21 are samples from the tests of these tools. 16 are broken on purpose, 5 use rare syntax:

- 10 in `ocamlformat/test/failing`, and its `disabled.ml` and `error1.ml`, are no valid OCaml;
- 4 in dune and merlin test how a syntax error is reported;
- `disambiguated_types.ml` and `sig_value.mli` have the types `t/2` that only the compiler prints;
- `repl.ml` is a session with the `# ` of the prompt;
- `pre42_syntax.ml` names a type and a value `nonrec`, a keyword since OCaml 4.2;
- `external_primitives.ml` of semgrep has `type t = external "word"`, which is not read yet.

## What the fallbacks were

The grammar knew the words of the language but not how a value is applied, so the walk guessed the
calls from the text of each line. What it guessed wrong was a constructor, a word of a type or the
same call twice under a shorter name. The line reader guessed too, by other rules, and a file fell
back where the two did not agree.

`ocaml_tokens.rs` now cuts a file as the lexer of OCaml does: comments inside comments, `{id|...|id}`,
`'a` and `'a'`, labels, operators by their first byte. Both readers start from these tokens and build
one tree (`src/parser/ocaml_tree.rs`), where the operators bind as the language says. One writer
records it (`src/parser/ocaml_record.rs`), so both write the same facts.

## What the facts hold

- A constructor (`Some x`) calls nothing, and neither does a type. An operator that the program
  defines is a call, `new c` calls `c`, and `o#m` calls `o.m`.
- A module, a module type and a class are containers. A `struct` that is given to a functor is a
  container without a name, `<anonymous>@line`.
- `val` in a module type is a function of it. A `val` at the top of an `.mli` file is not recorded:
  the `.ml` file beside it has the function.
- The code in `[%name ...]` is read. `[@name ...]`, `[%%name ...]` and `{%name|...|}` are not.

## What the facts leave out

A module is not looked up in other files: `Foo.bar` does not lead to `bar` in `foo.ml`, and what
`open Foo` brings in is not known.

`f` in `List.map f l` is a value that is handed on, not a call of `f`.
