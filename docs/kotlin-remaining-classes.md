# Kotlin: the remaining loss classes

State after `748313ad`: **98 loss rows** on `corpus45/kotlin` (8,138 `.kt`/`.kts`
files), 20 of them Kotlin rows over 19 files; the Kotlin FRCE table is 19
fallbacks, leading reason `DifferentialNameValue` (2,232 LOC). Measured with the
pinned corpus on the rented box:

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build /root/corpus45/kotlin --no-cache --frce-report

## Ranking

| class | rows | what disagrees | examples |
| --- | ---: | --- | --- |
| continued statement | 10 | The one-pass reader keeps a whole statement in one event at its head line; the CST writes one event per line and the guard pairs by line, so the names written on the following lines are missing: `it`, `objectFactory`, `try`/`cause`/`Throwable`, `override`/`Entry`. | `CommonizerTasks.kt:58`, `KotlinJsIrLinkConfig.kt:39`, `ProcessedFilesCache.kt:162`, `TestApplicationEngine.kt:108` |
| no parsed value | 5 | A `call`, `var` or `symbol` the lexer records has no counterpart: `jClass`, `field = ArrayList`, `get`, `properties`. | `TypesJVM.kt:52`, `ArtifactRequestBuilder.kt`, `CInteropCommonizerTask.kt:177` |
| head-line value | 4 | The head line's value differs by one name (`m:[m:[0,0]]` against the lexer's calls). | `build.gradle.kts:434`, `MapJsTest.kt:467` |
| name / tuple | 1 | A merged chain where the lexer writes a tuple. | `configurationFromTemplate.kt:174` |

## Tried and flat

- 99 -> 99: extending the continued-statement scan past the call and joining `::`
  chains (reverted).
- 99 -> 98: the same scan emitting a merge when the head call is unnamed and keeping
  every name it sees (`748313ad`, kept).
- 98 -> 98: naming each member's last segment as well (`Map.Entry` also `Entry`) in the
  K27/K28 scans (reverted).

## Where the next attempt should start

The continued-statement class is not one bug: each row's best CST candidate misses
one or two names that the lexer writes inside a nested lambda or a `try` body after
the call. A wider scan has now been tried twice with no net move; the next attempt
should debug one row's event ownership (`RG_GUARD_DEBUG=1` on the single file)
instead of widening the scan again.
