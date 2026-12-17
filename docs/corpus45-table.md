# corpus45 sweep - 2026-12-16 (C# and Elixir rows added 2026-12-17)

One fast-release (non-LTO) binary built from main `7f96df9a`, run per language directory
with `RG_AUDIT=1 RG_LOSSES=1 rust-graph build /root/corpus45/<lang> --no-cache`.
Runtimes are upper bounds (non-LTO binary). The C# row was swept on 2026-12-17 from
feature/csharp-1 (main 7f96df9a plus the C# reader fixes), the only row not from the
main binary. The Elixir row was swept on 2026-12-17 from main `f7440e59` over the
647 `.ex`/`.exs` files of the Elixir corpus.

```
lang	files	deep	lexer	fallbacks	rows	runtime_s	exit
c	1849	1849	0	0	0	33	0
cpp	514	403	111	111	2	37	0
crystal	1793	297	1496	1496	69	587	0
csharp	22100	21334	766	764	214	315	0
d	441	29	412	412	159	9	0
dart	4830	1014	3816	3816	499	281	0
elixir	647	168	479	479	3507	5	0
erlang	4335	3951	384	381	118	113	0
fortran	2261	2007	254	236	2186	61	0
go	6287	6212	75	74	43	214	0
haskell	764	609	155	155	4	143	0
java	4753	4664	89	50	33	49	0
js	1105	1105	0	0	0	79	0
kotlin	8952	8349	603	601	108	146	0
lua	669	658	11	10	8	21	0
nim	379	89	290	290	71	5	0
objc	57	41	16	16	0	1	0
pascal	3702	987	2715	2715	824	83	0
powershell	111	88	23	23	1	1	0
python	2783	2764	19	16	8	71	0
r	1148	321	827	826	6625	95	0
ruby	2010	1062	948	948	2034	145	0
sql	250	40	210	209	6	3	0
tcl	927	405	522	522	3	57	0
vb-only	73	0	73	73	0	0	0
zig	15851	12229	3622	3622	1828	101	0
```

Columns: lang, files, deep-chosen files, lexer-chosen files, files with a fallback,
loss rows, runtime seconds, exit code.

Read it honestly: a language is not done because its file percentage looks small - the
LOC-weighted fallback is the real measure, and rows are the progress bar (files only fall
when a file loses its LAST loss).
