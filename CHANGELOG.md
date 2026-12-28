# Changelog

All measured numbers below are from this worktree on 2026-11-08 and 2026-11-09:
Ubuntu 24.04.4 LTS, Intel Core i7-8550U, 8 cores, `x86_64-unknown-linux-musl`,
rustc 1.99.1. The commands that produced them are in `docs/DEEP_PARSER.md`
§10 and §11.

## [Unreleased]

### Changed

- **A rebuild over a warm cache takes half the time.** The JavaScript tree of
  1,102 files rebuilds in 0.69 s instead of 1.47 s when nothing changed, and
  builds without a cache in 1.30 s instead of 2.25 s (AMD Ryzen 5 7520U, 8
  threads, 2026-12-26). Unchanged records are read where they are instead of
  being copied twice, workers take files as they get free instead of waiting for
  the slowest of a batch, and files that import a name from one barrel share the
  search for it. The graph and the pack are the same bytes as before, `micros`
  aside.

### Fixed

- **Erlang:** a template of a module is read between its section marks. 1 file of the
  Erlang corpus falls back instead of 42, and that one is wrong on purpose. 29 of the
  42 were ASN.1 named `.py`, which is no longer read as Python and leaves the file
  count. See `docs/erlang-remaining-classes.md`.
- **C, C++ and Objective-C:** a directive behind a comment is a directive, a `for` over
  a braced `if` keeps its header, the last class of a file may lack its `;`, and a `.c`
  file with `@"text"` is Objective-C.
- **Shell:** a backtick ends the target of a redirect, which could hide the commands of
  many later lines, the word of a `case` may be pieces, and the words of a default such
  as `${1:?Missing argument}` are no commands.
- **Kotlin:** a setter's `field = value` keeps its name, a stray token in a lambda no
  longer ends it, a chain of infix calls behind a lambda is part of its statement, and
  `kotlin { … }` in a script writes its statements once. 20 of the `.kt` and `.kts`
  files of the corpus fall back instead of 39, and none of the 20 is valid Kotlin. See
  `docs/kotlin-remaining-classes.md`.
- **PHP is read as a language.** Both readers cut a file into the same tokens and
  build one tree, so the passes that wrote the names of a line again are gone. No PHP
  file of the corpus falls back; without those passes 41 of the 1,575 did. Either
  reader finds 18,528 functions and 36,069 edges, where the line reader found 16,302
  and 15,929, and `--deep` wrote 115,042 edges, most of them false. Namespaces, `use`,
  traits, declared types and `new A` are followed. The code of a Blade template that
  is outside of `<?php` is no longer read. See `docs/php-remaining-classes.md`.
- **A C struct named by a macro is a struct**: `struct TAG(node) {` was taken for the
  head of a function.
- **Awk is read as a language.** Both readers cut a file into the same tokens and
  build one tree, so the passes that wrote the names of a line again are gone. 13 of
  the 748 Awk files of the corpus fell back with those passes, and 150 without them;
  9 do now, and gawk rejects each of the 9. Either reader finds 922 functions and
  2,782 edges, where the line reader found 620 and 2,548, and `--deep` wrote 8,348
  edges. `@include`, `@load` and `@namespace` are followed, and a call of `split` or
  `gsub` no longer leads to a function of that name in some other file. See
  `docs/awk-remaining-classes.md`.
- **C and shell:** `enum { A, B } e = A;` keeps its value, `'\'` closes in a shell
  script, and a heredoc may stand before the `|` that goes on behind it.
- **PowerShell is read as a language.** Both readers cut a file into the same tokens
  and build one tree, so a pass that wrote every name of a line, and calls that the
  source does not hold, is gone. No PowerShell file of the corpus fell back with
  that pass, and 948 of 966 without it; none does now. Either reader finds 8,931
  edges out of those files, where the line reader found 1,859 and `--deep` wrote
  23,357, most of them more than once. An audited build of the corpus writes 102 MB
  instead of 1,063 MB, and `using module`, `Import-Module`, dot-sourced scripts and
  scripts called with `&` are followed. See `docs/powershell-remaining-classes.md`.
- **A quote behind a backslash opens no string in a shell script**, so
  `sed s/\"//g` no longer turns the next text into calls, and `mv $a.txt $b` is no
  call of `$a.txt`.
- **C# property lists and commented accesses parse.** `{ get; set; } = { "*" }`, a
  comment between `?` and `.`, and `"""…"""u8` cost no file its tree any more.
- **Dart is read as a language.** Both readers cut a file into the same tokens and
  build one tree, so a pass that wrote every name of a line, and calls that the
  source does not hold, is gone. Of the 4,686 Dart files of the corpus 813 fell
  back to the lexer, and 2,609 more would have without that pass; none does now.
  The graph of the `flutter` package has 84,437 call edges from either reader,
  where the line reader found 49,104 and `--deep` wrote 119,204. Getters, setters,
  operators, named constructors and the values of an `enum` are functions, a
  pattern binds its names, and imports are followed into `package:` paths, parts
  and `show` lists.
- **Zig is read as a language.** Both readers cut a file into the same tokens and
  build one tree, so a pass that wrote every name of a line, and calls that the
  source does not hold, is gone. Without it 1,012 of the 1,020 Zig files of the
  corpus fell back to the lexer; none does now. The graph of zls has 3,718 call
  edges, where the line reader found 1,250 and `--deep` wrote 14,057, most of them
  untrue. Its 357 types are classes with their methods, and its 301 imports are
  there. A method is found through the type of a variable or a field, and a file is
  a type as well.
- **C and C++ read past more macros.** A macro may stand beside a declarator, open
  a body, make a member or join two strings, and C++ knows constraints and
  `decltype` in types. Of the 15,005 files of the Zig corpus, most of them C
  headers, 1,248 fell back to the lexer, now 114 do. A comment behind an
  `#include` is no part of its path any more.
- **Objective-C and Objective-C++ are read from the grammar.** Blocks, literals,
  casts, lambdas, C++ classes, `new` and `delete`, and functions with a macro
  before or behind their name are in the tree now, so nothing is guessed from the
  text of a line. Of the 3,078 files of the Objective-C corpus 59 fell back to
  the lexer, now 11 do, and 4 of these are Objective-C. `--deep` reads the corpus
  in 2.4 s instead of 7.0 s. `NS_ENUM` declares the type it names and is no
  function. A here-string (`<<<"$x"`) in a shell script no longer hides the lines
  below it.
- **OCaml is read as a language.** Both readers cut a file into the same tokens
  and build one tree in which operators bind, functors apply and labels name
  their argument. None of the 355 files of the OCaml corpus falls back to the
  lexer, 4 did before; of some 9,160 files outside it 21 do instead of 755, all
  of them samples of syntax errors or of rare syntax. The graph no longer has
  calls of constructors and types or the same call twice under a shorter name. An
  audited build of the corpus takes 0.17 s instead of 0.74 s, and the graph of
  opam is 7 MB instead of 180 MB. The code in `[%name ...]` is read as well.
- **MATLAB and Octave are read as a language.** Both readers cut a file into the
  same tokens and build one tree, with the classes, methods, commands and blocks
  that were guessed from single lines before. Of the 1,641 files of the MATLAB
  corpus 109 fell back to the lexer, now 2 shell scripts do. The graph no longer
  has calls of comment words, of `elseif` or of a variable that is indexed, so it
  holds a third fewer calls. A class is found from other files, and so are the
  methods of its objects.
- **An `.m` file is told apart by its first words.** An expression that goes on
  with `+ (` in the next line made a MATLAB file an Objective-C one.
- **C macros that take part in the code are read.** A macro may name a type or a
  struct, be a member or a statement without its `;`, take a type as an argument
  or only annotate its neighbour. Of the 3,414 files of the PHP tree, 161
  fell back to the lexer, 157 of them C and C++ sources of php-src. Now 2 do:
  templates with `%HEADER%` in place of code.
- **A C function may be named `match`, `with` or `select`.** These control words
  of other languages took away its symbol and its body.
- **PHP calls of a value in brackets** (`(static::$run)($x)`), shell arrays and
  `$1` as an argument are read by both readers.
- **A large module no longer takes quadratic time.** The resolver compared every
  attribute access with every other one, and the guard copied each candidate
  symbol. One 8.4 MB Python file now builds in 3.9 s instead of 40.5 s (AMD
  Ryzen 5 7520U, 2026-12-26). Trees of ordinary files take the same time.
- **Languages do not share a family number.** Elixir had COBOL's and Swift had
  Java's, so a call could bind in a file of the other language.
- **Bound names are not references.** Names bound by a comprehension, closure,
  `let`, match arm, receiver or local declaration were recorded as references to
  a symbol of the same name.
- **A bare name in a Python function is never a method of its class**, and
  `import *` hands on every name without a leading underscore.
- **TypeScript `as` and `satisfies` name a type**, and only an object literal
  opens member symbols.

### Added

- `rust-graph-deep-scan bench LIST --rounds N` times whole-corpus parser passes
  the way the harnesses of the other parsers do.

## [0.2.2] - 2026-11-09

### Fixed

- **A chained call keeps its receiver's arguments.** `Path(path).resolve()`
  wrote the receiver as `["c",0,0,[]]` — the call without its arguments — so a
  reader had the outer call and a receiver that looked empty. The receiver is
  now the inner call's own form. Measured on the Felicity corpus: the lost-call
  fallbacks on Go's chain-heavy files fell from 57 to 23, and the Python shape
  `A(x).b()` stopped producing a difference at all.
- **Python keyword arguments carry their value.** `f(default=True)` wrote `0`
  for every argument after the first: the grammar spells the `=` as a child of
  the keyword argument, and `True`, `False` and `None` are keywords to the
  parser while the one-pass lexer reads them as names. Both are read now, so
  the argument, its name and its value reach the record.
- **A bare annotation is an event.** `rule_id: str` in a class body binds
  nothing and produced no record, while the lexer files an event for it; every
  dataclass-shaped class lost that event and forced a fallback.
- **`fn default()` has a name.** `default` is a contextual keyword in Rust and
  the definition came out anonymous.
- **A method is paired by its owner, and its binders compare as a set.** Every
  class has an `__init__`, so the guard compared one class's events against
  another's and blamed the file for an event that was in the record. Binder
  lists also compared as raw text, which the languages spell differently
  (`["name","incoming"]` against `["incoming","name"]`).
- **A pattern is not a call.** `match x { Some(t) => … }` and
  `if let Some(t) = …` made the lexer file a call to `Some`; the CST records a
  pattern. The line settles it, and the difference is counted as its own class
  instead of forcing a fallback.

- **A name the source does not declare is not a loss.** `pub(crate) struct
  Meter` made the lexer file a symbol named `pub`, and the guard read the line
  as declaring it because it also declares `Meter`. A claimed name now has to
  follow its declaration keyword or be written before an `=`.

## [0.2.1] - 2026-11-09

### Fixed

- **An f-string's `{...}` field is code, not a string.** The Python grammar now
  opens a field mode with its own brace depth, so `f"{len(x)}"` contains a
  `call` node, `f"{ {'a': 1}['a'] }"` closes at its own brace, `!r` and `:>{w}`
  specs parse, a nested f-string restores the outer quote, and `f"{}"` is an
  error exactly as Python says. A broken field abandons the whole string with
  one `pop FSTRING` unwind instead of swallowing the rest of the file.
- **Template substitutions in JavaScript, TypeScript, TSX** get the same
  treatment: `${f(x)}` is an expression, a nested template keeps its own frames,
  a tagged template is a call with the literal as its argument.
- **`x: T = f()` lost its call**: the walk had no case for an annotated
  assignment, so the value was never read.
- **`x = lambda k: f(k)` lost its body**: the grammar writes the binding as a
  definition node and nothing read the lambda inside it.
- **`assert a(x), b(y)` dropped everything after the comma**; it now reads every
  value-bearing child, as the lexer does.
- **The guard compared event counts, not values.** A record whose `return` lost
  a value could still replace the lexer's. It now compares the shape of each
  event (targets and the names/calls/constants in the value) and keeps the
  lexer's record when anything differs. It also stops counting the lexer's own
  artefacts (`.call`, `assert` read as a call) as losses, and compares the class
  bindings.
- **Two Python grammar copies drifted**: `src/deep/python.rs` was a stale fork of
  the crate's grammar, so the facts path and the harnesses disagreed. One file
  is compiled by both now, and the same is true for JavaScript.

### Added

- **Fact tables for Rust, Go and Java**, alongside the existing Python and
  JavaScript/TypeScript ones. `lang_for` answers for `RS`, `GO` and `JAVA`, so
  those files can take the CST path; JSON deliberately stays out.
- `--compare`: parses every file both ways and prints symbols, calls and imports
  per side without choosing. The per-file choice is now named in the JSON
  (`path_choice`) and counted (`paths`), so a tree's split is auditable.
- Kotlin, Scala, Swift and Dart corpora: every sample parses clean, with
  interpolation parsed as expressions.
- C and C++: 84 → 185 and 92 → 169 clean files on a 331-file real corpus.
- PHP: 436/1553 real files clean → 5048/5053 across eight projects.
- Ruby: interpolation fields, command calls and heredocs.

### Measured

| tree | files | calls deep / lexer | imports deep / lexer |
|:--|--:|--:|--:|
| Felicity (Python) | 68 | 5638 / 5547 | 710 / 710 |
| rust-graph itself (Rust) | 29 | 7841 / 7589 | 304 / 295 |
| webchat_harness runtime (JS) | 11 | 547 / 541 | — |

Grammar corpora after this release: PHP 5048/5053 real files clean, shell
297/300 (two of the three are not shell), C 185/229, C++ 169/249, CSS 250/256,
HTML 336/383, Kotlin and Scala 8/8 each on their fixtures, Swift 9/9 and Dart
8/8 on their corpora.

Suite: 1442 tests with `--features "deep parser"`, 488 without. Deep release
binary 2,796,192 B; default build unchanged.

## [0.2.0] - 2026-11-08

### Added

- The deep parser behind `--features "deep parser"`: a lossless CST parser with
  error nodes, recovery and a step/time/depth budget. `rust-graph build` gains
  `--deep` (force the CST), `--lexer` (force the one-pass lexer) and an
  automatic mode that uses the CST where a grammar exists.
- `rust-graph-deep-scan` (`--features parser`): `tree`, `sexp`, `probe`,
  `bench` and `compare`, for inspecting a tree or timing a corpus.
- `crates/deep-grammars`: 43 `grammar!` blocks with hand lexers and fixtures,
  covering 40 of the project's 43 languages in that crate. The shipped
  `--deep` path wires 6 of the 43 languages (Python, Rust, JavaScript,
  TypeScript, Go, Java) plus JSON; every other language falls back to the
  one-pass lexer and the fallback is reported.
- `deep-conformance`: scan, summary, gates and diff over a corpus.
- `deep-fuzz`: deterministic mutation fuzzer, shrinker and tree checker.
- `crates/deep-bench`: corpus verification, the alternating 2× comparison and
  peak-RSS measurement.
- `docs/DEEP_PARSER.md` (design, recovery, incremental re-parse, measurements)
  and `docs/RELEASE.md` (the release gate sequence).

### Measured

| gate | value |
|:--|--:|
| `cargo test --workspace` | 416 passed, 0 failed, 19 ignored, 86.15 s |
| `cargo test --workspace --features "deep parser"` | 718 passed, 0 failed, 20 ignored, 110.68 s |
| default release binary | 837,496 bytes, unchanged sha256 |
| release binary with `deep parser` | 1,577,280 bytes (1.88×) |
| `rust-graph-deep-scan` release | 2,089,096 bytes |
| graph build, Python stdlib, `--lexer` | 2.10 s median, 7,940 kB peak RSS |
| graph build, Python stdlib, `--deep` | 4.03 s median, 7,888 kB peak RSS (1.92× wall) |
| one 1 MiB Python file, deep parse + extract | 258.6 ms vs 230.6 ms lexer; 29,428 kB vs 4,096 kB peak |
| deep scan, 568 files / 10.6 MB | 349.1 ms, 30.4 MB/s, 568/568 clean, 14,004 kB peak RSS |
| fuzz, 6 languages, seed 20261108 | 320,822 inputs, 0 panics, 0 hangs, 0 bad trees, 0 over 512 MB |
| conformance, Python 3.12 stdlib | 568/568 clean (100.0 %), 18.71 MB/s aggregate, cold start 0.066 ms |

### Not measured

- The 2× Tree-sitter gate. Tree-sitter is not installed on this machine and
  there is no C compiler (`cc`, `gcc`, `clang`, `pkg-config` all missing), so
  `bench/build-tsdrv.sh` cannot run and `crates/deep-bench compare` exits `2`
  without a ratio. No ratio is claimed in this release.

### Changed

- The crate version is now `0.2.0`. The default build is byte-identical with
  the features off.
