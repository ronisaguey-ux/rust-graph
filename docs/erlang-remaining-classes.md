# Erlang: the remaining loss classes

State of 2026-12-28 on `corpus45/erlang`. **1 file falls back**, 42 before, with no
loss row, 4 before. Of the 3,915 Erlang files it is 1, 5 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/erlang --no-cache --frce-report

`corpus45-table.md` had 47 fallbacks and 3 rows. That was an older build: the commit
this work started from has 42 and 4.

| Fallbacks | before | now |
| --- | ---: | ---: |
| ASN.1 named `.py` | 29 | not read |
| Erlang | 5 | 1 |
| C, C++ and Objective-C | 6 | 0 |
| Shell | 2 | 0 |

**29 of the 41 are gone because they are no longer counted.** They are specifications
of the `asn1` application, examples and test data, that are named `.py`. A `.py` file
that begins with `Name DEFINITIONS` is no Python, and there is no reader for ASN.1, so
it is left out like a `.ts` file that holds a video. The directory has 4,306 files now,
4,335 before. The other 12 are read.

## What remains

`common_test/test/ct_auto_compile_SUITE_data/bad_SUITE.erl` ends in `bad_bad_suite`,
without a stop. It is wrong on purpose, and the test is that it does not compile. It
has 1 error in 19 nodes, and a file with more than 1% of error nodes falls back.

## What the other 12 were

- Erlang (4 files): the sources of the `wx` generator are templates. `<<Name` and
  `Name>>` stand on lines of their own around a section, and `-vsn(~s)` has a place to
  fill in. Between two forms such a line is read like a comment. A form that is a
  binary goes on behind its `>>`, at least with its stop.
- C, C++ and Objective-C (6 files):
  - `/* old */ #define A 1` is a directive, as a comment is a blank there.
  - `for (…)` over `if (…) {` lost the header of the loop in the line reader.
  - `FIELDS(field(int, a) field(int, b))`: calls in a row in the argument of a macro
    are no types.
  - The last class of a file may lack its `;`, for the file that includes it writes it.
  - `@endcode` in a comment is no `@end`, so the header is C++ and not Objective-C.
  - A `.c` file with `@"text"` in its code is Objective-C.
- Shell (2 files): the word of a `case` may be pieces (`case :"$x" in`), and a backtick
  ends the target of a redirect (`` `run 2>/dev/null` ``). Without the second, a script
  could lose the commands of many lines and no error said so. The words of
  `${1:?Missing argument}` are no command.

The same rules serve every corpus. None has a new file that falls back, and
`perl5/cflags.SH` no longer does. One loss row is new, in
`ohmyzsh/plugins/zsh-autosuggestions/src/bind.zsh`, which fell back before too.

## Where the next attempt should start

Not at the count. The guard only sees what one of the two readers has.
