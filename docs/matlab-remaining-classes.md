# MATLAB: the remaining loss classes

State of 2026-12-27 on `corpus45/matlab` (1,641 files, 1,617 of them `.m`): no `.m` file falls back,
107 before, and none has a loss row or an error node.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/matlab --no-cache --frce-report

5,321 `.m` files from outside the corpus, which no rule was written for before they were first read
(chebfun, CVX, export_fig, matlab2tikz, the robotics toolbox and the statistics package of Octave),
went from 613 fallbacks to none. The first pass left 37 of them, all for one reason: a property whose
value is a function without a name, `f = @(b, x) x * b`.

## What remains

`octave/bootstrap-funclib.sh`, once in each of the two Octave trees, falls back with one loss row. It
is the work of the shell reader.

Some files outside the corpus hold an error node, too few to fall back. `do` is a control word of
Octave and a name in MATLAB: `[dz; dn; dv; do]` ends its bracket at the `do`.

## What the 109 were

The grammar cut a file into words and marks without any structure, and the walk guessed the facts
from the text of each line. To cover what the line reader might have read, it also wrote values and
calls that no line of the file holds. So a file that did not fall back was not read well either: the
graph had calls of `Copyright`, `elseif` and of variables that are indexed.

`matlab_scan.rs` now cuts a file into names, texts and operators: whether a `'` transposes or quotes,
whether a blank in a bracket separates two elements, whether `hold on` is a command. `matlab_tokens.rs`
says what each is where it stands and pairs every block with its end. Both readers start from these
tokens and build one tree (`src/parser/matlab.rs`), and one writer records it
(`src/parser/matlab_record.rs`), so they write the same facts.

## What the facts leave out

`a (1)` calls `a` or picks an element of it. A name that the function assigns or takes is a variable;
any other is a call, also if the variable comes from `load` or `eval`.

A class is found from another file by its name, in the same folder or where only one class has it.
Dotted package names (`pkg.Class`, `pkg.Class.method`, `pkg.function`) are resolved through
package folders (`+pkg/Class.m`, `+pkg/function.m`), preferring the package root nearest the
caller. Class-definition folders (`@Class`) are still not resolved by their full package name.
