# C#: the remaining loss classes

State of 2026-12-24 on `corpus45/csharp` (21,968 `.cs` files read): **10 fallbacks**,
301 before. 7 loss rows over 7 files, 280 over 146 before.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/csharp --no-cache --frce-report

## What remains

| class | files | what they are |
| --- | ---: | --- |
| a branch cuts a statement in half | 5 | `Interop.IOErrors.cs`, `BlockingCollection.cs`, `ThreadPoolWorkQueue.cs`, `HttpClientHandler.AnyMobile.cs`, `XPathConvert.cs`: an operand, an argument list or a brace opens on one side of `#else` and closes behind `#endif`. |
| a branch cuts the head of a declaration | 4 | `CodeTypeReference.cs`, `CodeTypeReferenceCollection.cs`, `ActivatorUtilities.cs`, `CmsSigner.cs`: both sides write a head and share one body. |
| no C# | 1 | `EnumHelper.cs` opens with a stray `?` in front of `using System;`. |

In the first nine neither side of the branch is a construct of its own, so no rule can
name it, and the two readers join the halves at different places.

## What the 301 were

- The CST side did not walk the tree for its values. It re-read the text of a member
  and guessed calls from its tokens (4,500 lines, with a recovery for each guess). The
  forms are read from the tree now, and a call is recorded once however many values
  hold it: 2.4 M deep calls where there were 11.2 M.
- Forms the grammar had no rule for: queries, patterns with designators, function
  pointers, `ref` operands, several declarators, base arguments, both sides of a branch
  inside an expression.
- `?`, `!`, `>` and `=>` mean two things each. The lexer tells them apart by what
  follows, so a rule no longer tries the wrong one first.
- The one-pass reader opened a function named `using`, `lock` or `fixed` for a header
  with a block, read `#if false` as code, lost the names of enum members and of generic
  types, and took `@class` for the keyword.

## Where the next attempt should start

Not at the count. A branch that cuts a construct needs a reader that parses the file
once per side and merges the facts; that would serve C and C++ too.
