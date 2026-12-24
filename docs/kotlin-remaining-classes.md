# Kotlin: the remaining loss classes

State of 2026-12-24 on `corpus45/kotlin` (8,138 `.kt`/`.kts` files, 7,984 of them
read): **31 fallbacks**, 90 before. 13 loss rows over 12 files, 68 over 46 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/kotlin --no-cache --frce-report

## What remains

| class | files | what they are |
| --- | ---: | --- |
| `CST_DEGRADED:recovery` | 19 | Files that are no Kotlin yet: test templates of the Gradle plugin with placeholders between the statements, the Maven archetype (`package ${package}`), and two `DontCompile.kt` that are wrong on purpose. |
| `CST_MISSING_KIND:call`, `PAIR_AMBIGUOUS:1` in a template | 11 | `build.gradle.kts` with a placeholder where a name or a value belongs (`<targetA>`, `<is_static>`, `<JsEngine>`). Each reader makes its own sense of the brackets. |
| the same in Kotlin | 1 | `SymbolsAnalysisPlugin.kt:80`, below. |

`SymbolsAnalysisPlugin.kt:80` is `} override x.y applyIf { … }`: a chain of infix
calls behind a lambda of several lines. The one-pass reader has closed the
statement with the lambda, so it reads the chain as one of its own and pairs its
words differently. Leaving a word out would end the fallback and lose a true name.

## What the 90 were

- The one-pass reader skipped the value of every property: `val x = f()` left no
  event and no call. It also opened a function for every call with a block
  (`tasks.register("x") {`), 12,594 of them on this corpus.
- The CST side did not walk the tree for its values. It scanned the text again,
  line by line, to imitate the other reader (2,100 lines). The forms are read from
  the tree now, and each call is recorded once.
- A line break ended a statement by the next character alone. It takes the state of
  the line: an infix name, an annotation or an open list of type arguments goes on,
  a leading sign does not.
- Forms the grammar had no rule for: loops without a block, `companion { }`, backing
  fields, context types, named destructuring, guards in `when`, `$$"…"`.

## Where the next attempt should start

Not at the count: 30 of the 31 files are no Kotlin. Open are facts neither reader
writes, such as the types of properties and the operators behind an infix name.
