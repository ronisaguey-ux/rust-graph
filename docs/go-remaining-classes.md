# Go: the remaining loss classes

State of 2026-12-24 on `corpus45/go` (11,809 `.go` files read): **26 fallbacks**, 211 before.
1 loss row in 1 file, 198 in 172 files before. No file that is valid Go falls back.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/go --no-cache --frce-report

## What remains

| class | files | what it is |
| --- | ---: | --- |
| `CST_DEGRADED:recovery` | 25 | Test inputs of the Go compiler, `go/parser` and `cmd/cover` that are wrong on purpose: `goto ;`, `func f[a, b /* ERROR */ 0]()`, a file of prose. They have more error nodes than a tree may have to be trusted. |
| `CST_MISSING_KIND:call` | 1 | `internal/types/testdata/spec/untyped_lit.go:485`, `_ = append(s, {1} == s)`: a proposal for literals without a type, which `gofmt` rejects too. |

`gofmt -e` rejects all of them but `issue70957.go`, whose `goto ;` the compiler rejects.

## What the 211 were

- The package had two copies of the Go grammar, and the one it compiled was the older.
- The line reader took what stands in front of a group for its callee: a parameter list
  before a result list, a type in parentheses before its operand (`([]byte)(s)`,
  `(chan int)(c)`), a field of a struct type, the last word of the line above.
- A control header ended at the first brace, also if that opened a function
  (`if ok := func() bool { … }(); ok {`) or a literal (`if e, a := []T{x}, y; e != a {`).
- The walk nested one level per operator, so a table of 300 joined strings was cut off.
- The guard skipped calls it took for macros (`!(f(x))`) or match arms (`=>` in a string).

## Other code

The same build on Go that no rule was written from, except that five causes were found in
the test tree:

| files | before | after |
| --- | ---: | ---: |
| 3,000 files of downloaded modules, picked at random | 52 | 2 |
| `test/` of the Go project (3,210) | 105 | 67 |

The 2 are wrong on purpose. Of the 67, `gofmt` accepts 7:

- `func() int(f)`, a conversion to a function type without parentheses (2 files);
- a value nested more than 100 levels deep (2 files);
- `defer func() func() { … }()()`, where the second call has no event in the tree;
- `for i, *(arr[f()]) = range x`, whose second target the line reader does not name;
- `T{"a", "b"}.m(F[K, V]())` on lines that follow each other.

## What the facts leave out

- A name in parentheses in front of a group, `(f)(x)`, is read as a type. Go calls a
  function without the parentheses, and no syntax tells the two apart.
- A chain of 4,000 selector calls (`a.b(1).b(1)…`) ends the process in the tree reader:
  the shared walk of values recurses. This was so before.
- A function with thousands of `if x := func() … {` headers takes more than ten seconds
  in both readers. This was so before.

## Where the next attempt should start

At a literal without a type as an operand. The grammar looks three tokens ahead, and a
statement may start with a block, so `{1} == s` needs the token behind the closing brace.
