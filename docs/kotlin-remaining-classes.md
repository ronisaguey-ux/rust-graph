# Kotlin: the remaining loss classes

State of 2026-12-28 on `corpus45/kotlin`. Of the `.kt` and `.kts` files **20 fall
back**, 39 before, with 1 loss row, 26 before. The whole directory, which holds C and
shell files too, has 23 fallbacks and 2 rows, 42 and 27 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/kotlin --no-cache --frce-report

The state of 2026-12-24 (31 fallbacks) had grown to 39 by a change made for Awk: a
node called `field` was opened in the target of an assignment, and Kotlin's
`field = value` in a setter lost its name.

## What remains

| class | files | what they are |
| --- | ---: | --- |
| `CST_DEGRADED:recovery` | 19 | Files that are no Kotlin yet: 15 test templates of the Gradle plugin with placeholders such as `<targetA>("targetA")`, the Maven archetype (2 files, `package ${package}`), and two `DontCompile.kt` that are wrong on purpose. |
| `PAIR_AMBIGUOUS:1` | 1 | `xcodeDirectIntegration/shared/build.gradle.kts`, a template: `isStatic = <is_static>` reads as a comparison that goes on in the next line. |

Most of the 19 hold one error in 13 to 91 nodes, and a file with more than 1% of
error nodes falls back. That limit is right: it is the file that is wrong.

The other 3 files of the directory are two C headers that are no C on purpose, and
`ktor/switch-base-branch.sh:227`, a shell line.

## What the last 19 were

- `field = value` in a setter (8 files), see above.
- A stray token in a lambda ended the lambda: `kotlin { <Target>("host") { … } … }`
  kept nothing behind the `<`. The generator of the parsers now recovers in a list that
  is all a group holds, also when the list is a rule of its own. A list that only ends
  a group, such as the arguments of its last call, still ends at the first other token.
  This serves every grammar: 14 Visual Basic files of `corpus45` no longer fall back
  either, and no corpus has a new fallback.
- `} override x.y applyIf { … }`, a chain of infix calls behind a lambda of several
  lines, was a statement of its own to the one-pass reader. It states nothing now, and
  what it calls is kept.

The Dart corpus holds Kotlin too, and its last 3 fallbacks were Kotlin files. Two had
an infix call behind a lambda, `every { a } returns (b)`; the third lost the call
`layout.buildDirectory.value(…)` in a script, as `value` is a keyword in other places.
It has none now.

Two losses the guard does not count were found on the way. The statements of a lambda
in a script (`kotlin { … }`) were written twice, and `task("x") { … }` was no call.

## Where the next attempt should start

Not at the count: all 20 files are no Kotlin. The two readers still write many rows
differently for files that pass. The next step is one tree for both, as Awk and PHP
have it.
