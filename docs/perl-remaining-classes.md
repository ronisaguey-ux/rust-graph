# Perl: the remaining loss classes

State of 2026-12-25 on `corpus45/perl` (199 `.pl` and `.pm` files): **0 fallbacks**, 196
before. On 1,387 files from elsewhere 0 fall back, 1,339 did. 0 loss rows on both; there
were 14 and 31.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/perl --no-cache --frce-report

The folder holds 146 other files, nearly all C, headers and shell. 63 of those still fall
back, for their own readers.

## What remains

No Perl file of either set falls back or loses a fact. A damaged file still falls back when
more than one node in a hundred is an error: of 1,500 files made by cutting, splicing and
noise about 640 do.

## What the 196 were

Nearly every file had too many error nodes, 23,646 in 192 of 198 files. The old grammar cut
its tokens without knowing what stood before them, so one `/`, one here-document or one `'`
in a comment block could turn the rest of a file into noise. It had no rule for a call
without parentheses, `print FH "a"`, `map { ... } @a`, `$self->$name`, `@{$a}{@b}`, `do`
blocks with a modifier, or `sub f(&@)`. The few loss rows only came from files that parsed.

What a token is in Perl depends on what stands before it. A `/` divides or opens a pattern,
a `{` opens a block, a hash or an index, a `<` compares or reads a line, `%` and `&` are
operators or sigils, a word is a call, a key, a class or a file handle. `perl_tokens.rs`
settles each by the token before it, or looks ahead once, and both readers start from its
tokens. `perl_scan.rs` finds where quotes, here-documents and documentation end, and the
code inside a text. They build one tree, and one writer records it, so they write the same
facts.

A word is a call when the file declares or imports it, when it is a function of the
language, or when what follows can only be its arguments.

Of the calls that find a target 3,904 rows are left on the corpus and 2,970 were there
before; on the other files 20,888 and 13,486. The calls that are gone were none: `eq`,
`unless` and `defined` read as names, words of documentation, words in a text.

## What the facts leave out

- What a program puts into its symbol table while it runs: `*{"a::$b"} = sub { ... }`,
  `monkey_patch`, `AUTOLOAD`, and accessors made by `has` of Moose or Mojo.
- `$1` is a name of its own. That it comes from the pattern before it is not said.
- `new A(1)` is a call of `A->new`. Other calls in that order, `method $object 1`, are not.
- A function of the file that is named as one of the language, `sub close`, is only found
  by `&close`, `$self->close` or `A::close`.
- `foreach \my %h (@a) { ... }`, whose block is read as an index, and source filters.
- `use if $x, "B"` is an import of the name `B` from a module `if`.
- Whether a list or a single value is wanted.

## Where the next attempt should start

At calls on what a method returns. `$self->app->log->info` finds `app` and nothing after
it, as no function says what it returns. A `has log => sub { Log->new }` would say it.
