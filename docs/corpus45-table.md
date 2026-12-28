# corpus45 sweep — 2026-12-25 (43 languages)

A non-LTO release binary built from this branch, full sweep on 2026-12-25; JavaScript row re-swept 2026-12-26 with the final release binary, MATLAB, OCaml, Objective-C, Zig and PowerShell rows 2026-12-27, Awk, Dart, PHP, Kotlin and Erlang rows 2026-12-28, Shell row re-swept 2026-12-28 with the final release binary;
run per corpus directory with `RG_AUDIT=1 RG_LOSSES=1 rust-graph build <dir> --no-cache`.

```
lang	files	deep	lexer	fallbacks	rows
c	1849	1849	0	0	0
cpp	514	513	1	1	1
csharp	22100	22070	30	30	20
clojure	348	348	0	0	0
cobol	3576	3564	12	11	4
crystal	899	898	1	1	1
d	441	439	2	2	2
dart	4830	4830	0	0	0
elixir	698	695	3	3	0
elm	239	239	0	0	0
erlang	4306	4305	1	1	0
fsharp	323	319	4	4	5
fortran	2261	2261	0	0	0
go	10560	10524	36	36	15
groovy	3513	3510	3	1	0
haskell	764	763	1	1	0
java	4753	4730	23	21	5
javascript	1105	1105	0	0	0
julia	238	237	1	1	1
kotlin	8780	8747	33	23	2
lua	669	666	3	3	0
matlab	1641	1639	2	2	2
nim	379	379	0	0	0
objective-c	2481	2477	4	4	4
ocaml	355	355	0	0	0
pascal	3670	3638	32	31	12
perl	345	281	64	63	6
php	3414	3412	2	2	0
powershell	2459	2458	1	1	7
python	2323	2320	3	3	2
r	1148	1135	13	13	11
ruby	2001	1983	18	18	28
rust	94	90	4	3	30
scala	798	798	0	0	0
bash	583	452	131	131	147
solidity	442	442	0	0	0
sql	250	178	72	68	0
swift	891	839	52	52	23
tcl	927	906	21	21	1
typescript	1101	1101	0	0	0
vb-only	13702	13567	135	135	81
zig	15005	14890	115	114	184
awk	810	799	11	11	2
```

Columns: language, files parsed, deep-chosen files, lexer-chosen files, files with a fallback, loss rows.

Read it honestly: a language is not done because its file percentage looks small — the
LOC-weighted fallback is the real measure, and rows are the progress bar (files only fall
when a file loses its LAST loss).
