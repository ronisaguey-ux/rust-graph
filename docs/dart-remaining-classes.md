# Dart: the remaining loss classes

State of 2026-12-27 on `corpus45/dart` (4,830 files: 4,686 of Dart, 70 of Kotlin and 74 of ten other
languages, for the corpus holds the native parts of Flutter apps). 3 files fall back, 816 before, with 3
loss rows in 3 files, as before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/dart --no-cache --frce-report

| Fallbacks | before | now |
|:--|--:|--:|
| Dart | 813 | 0 |
| Kotlin | 3 | 3 |

## What the 813 before were worth

They were the visible part. A pass over the text wrote every name of a statement, and calls that the
source does not hold, so that less could be missing. With that pass off, 2,609 more files fell back. It is
gone, and nothing of its kind took its place: a scanner cuts a file into tokens, both readers build one
tree from them, and the facts are written from the tree.

On the `flutter` package the line reader found 49,104 call edges and the grammar, with that pass, 119,204.
Both find the same 84,437 now. Its functions are 39,449, where the line reader had 19,475 and the grammar
10,065: getters, setters, operators, constructors with and without a name, and the values of an `enum` are
functions as well.

## What remains

Three files of Kotlin, which this work left alone:

- `FlutterTaskHelperTest.kt`, `FlutterPluginTest.kt`: `every { a } returns (b)`. The line reader takes the
  infix function `returns` for a call with an argument list.
- `build.gradle.kts` of `integration_test`: a chain of members over more than one line.

## What the facts leave out

- `typedef A = b.C` declares no other name for the class, so a call on `A` leads nowhere.
- What `hide` lists is not kept from the names an import brings in. `show` is followed.
- `package:name/x.dart` is looked for in `lib` of a folder `name`, or of a folder that has
  `lib/name.dart`. `pubspec.yaml` is not read, so a package under another folder name is not found.
- A value whose type only inference knows, such as the result of a call, leads to no method.
- A setter and a getter of one name are two functions; an assignment to the field calls neither.
