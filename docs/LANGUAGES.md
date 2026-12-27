# Languages

43 languages, 91 extensions. `.m` is resolved by content — Objective-C and MATLAB
look alike at a glance and do not at the first line. `rust-graph languages` prints
the authoritative extension table.

`Total files` is every file found for that language in the last full sweep;
`Files with fallback` fell back to the lexer; `Loss rows` is what they cost.
`—` means the language was under the file gate and its rows were not counted
separately.

| Language | Extensions | Total files | Files with fallback | Loss rows |
|:--|:--|--:|--:|--:|
| C | `.c` `.h` | 1,849 | 0 | 0 |
| C++ | `.cc` `.cpp` `.cxx` `.hh` `.hpp` `.hxx` `.ipp` | 514 | 1 | 1 |
| C# | `.cs` | 22,100 | 30 | 20 |
| Clojure | `.clj` `.cljc` `.cljs` | 348 | 0 | 0 |
| COBOL | `.cbl` `.cob` `.cpy` | 3,576 | 11 | 4 |
| Crystal | `.cr` | 899 | 1 | 1 |
| D | `.d` | 441 | 2 | 2 |
| Dart | `.dart` | 4,830 | 825 | 8 |
| Elixir | `.eex` `.ex` `.exs` `.heex` | 698 | 3 | 0 |
| Elm | `.elm` | 239 | 0 | 0 |
| Erlang | `.erl` `.hrl` | 4,335 | 47 | 3 |
| F# | `.fs` `.fsx` | 323 | 4 | 5 |
| Fortran | `.f` `.f03` `.f08` `.f90` `.f95` `.for` | 2,261 | 0 | 0 |
| Go | `.go` | 10,560 | 36 | 15 |
| Groovy | `.gradle` `.groovy` | 3,513 | 1 | 0 |
| Haskell | `.hs` `.lhs` | 764 | 1 | 0 |
| Java | `.java` | 4,753 | 21 | 5 |
| JavaScript | `.cjs` `.js` `.jsx` `.mjs` | 1,105 | 0 | 0 |
| Julia | `.jl` | 238 | 1 | 1 |
| Kotlin | `.kt` `.kts` | 8,780 | 44 | 26 |
| Lua | `.lua` | 669 | 3 | 0 |
| MATLAB | `.m` (by content) | 1,641 | 109 | 129 |
| Nim | `.nim` | 379 | 0 | 0 |
| Objective-C | `.mm` `.m` (by content) | 2,445 | 768 | 762 |
| OCaml | `.ml` `.mli` | 355 | 6 | 6 |
| Pascal | `.dpr` `.pas` `.pp` | 3,670 | 31 | 12 |
| Perl | `.pl` `.pm` | 345 | 63 | 6 |
| PHP | `.php` `.phtml` | 2,925 | 142 | 54 |
| PowerShell | `.ps1` `.psm1` | 2,459 | 305 | 307 |
| Python | `.py` `.pyi` | 2,323 | 3 | 2 |
| R | `.r` `.rmd` | 1,148 | 13 | 11 |
| Ruby | `.gemspec` `.rake` `.rb` | 2,001 | 18 | 28 |
| Rust | `.rs` | 94 | 3 | 30 |
| Scala | `.sc` `.scala` | 798 | 0 | 0 |
| Shell | `.bash` `.ksh` `.sh` `.zsh` | 583 | 192 | 200 |
| Solidity | `.sol` | 442 | 0 | 0 |
| SQL | `.ddl` `.sql` | 250 | 68 | 0 |
| Swift | `.swift` | 891 | 52 | 23 |
| Tcl | `.tcl` | 927 | 21 | 1 |
| TypeScript | `.cts` `.mts` `.ts` `.tsx` | 1,101 | 0 | 0 |
| Visual Basic | `.bas` `.cls` `.vb` `.vbs` | 13,702 | 135 | 81 |
| Zig | `.zig` | 15,005 | 1,739 | 47,291 |
| AWK | `.awk` | 810 | 300 | 135 |

Adding a language is one table row in `src/langs.rs` — extensions, tag, keyword
sets, comment style, definition patterns. No grammar to generate, no build step.
