# PowerShell: the remaining loss classes

State of 2026-12-27 on `corpus45/powershell` (2,459 files: 966 of PowerShell, 1,443 of C# and 50 of four
other languages, for the corpus holds PowerShell itself). 1 file falls back, 14 before, with 7 loss rows in
1 file, 23 in 14 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/powershell --no-cache --frce-report

| Fallbacks | before | before, the pass over the text off | now |
|:--|--:|--:|--:|
| PowerShell | 0 | 948 | 0 |
| C# | 7 | 7 | 1 |
| Shell | 7 | 7 | 0 |
| Loss rows | 23 | 975 | 7 |

The 305 files and 307 rows that the tables of this folder gave until now were older than the baseline:
two changes of 2026-12-26 had already brought the count down to 14.

## What the 0 before was worth

Nothing. A pass over the text wrote every name of a statement, and calls that the source does not hold,
so that nothing could be missing. With that pass off, 948 of the 966 PowerShell files fell back. It is
gone, and nothing of its kind took its place: a scanner cuts a file into tokens, both readers build one
tree from them, and the facts are written from the tree. 965 of the 966 files parse with no error node. The
other one, `test/perf/benchmarks/assets/compiler.test.ps1`, is not valid at line 688.

Both readers write the same facts for every PowerShell file of the corpus. Before, an audited build and
`--deep` took them from the grammar and the pass, any other build from the line reader:

| PowerShell files | before, line reader | before, grammar | now |
|:--|--:|--:|--:|
| Functions | 2,129 | 4,910 | 3,186 |
| Classes and enums | 177 | 604 | 319 |
| Rows of edges | 1,859 | 23,357 | 8,931 |
| Imports | 0 | 35 | 1,076 |

The grammar's graph had most functions twice, as `Get-X` and as `get-x`, and a call from the module as well
as from each of the two. Without regard to case it had 3,086 functions and classes, and 223 of them are not
there now: names that kept their scope (`script:gitTags`), names cut short (`test` for `test-1`), attributes
and keywords (`ValidateSet`, `if`, `new`), and functions in the text of a string.

965 of the imports lead to a file: `using module`, `Import-Module`, and a script that is dot-sourced or
called with `&`. The graph of an audited build is 102 MB, where it was 1,063 MB; that of a plain build is
71 MB, as before.

## What was wrong in the shell and in C#

- Shell: a quote behind a backslash, as in `sed s/\"//g`, opened a string, and `mv $a.txt $b` was a call
  of `$a.txt`.
- C#: a property could not start with `= { … }`, a list of one value was no list to the grammar, a comment
  between `?` and `.` made a conditional of `a?.b`, and the `u8` behind `"""…"""` was a name.

## What remains

`src/System.Management.Automation/namespaces/FileSystemProvider.cs`, a C# file. An `#if` and its `#else`
each close the same brace. The grammar reads both branches, so one brace is closed twice.

## What the facts leave out

- `New-Object Tool` finds no class of a module that lists its functions with `Export-ModuleMember`.
- A module that is found only through `$env:PSModulePath` is not looked for.
- A command whose name is a value, `& $tool`, leads to no function.
- What `Invoke-Expression` runs is a text.
