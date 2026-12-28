# PHP: the remaining loss classes

State of 2026-12-28 on `corpus45/php` (3,414 files: 1,727 of C, 1,575 of PHP, 91 of C++ and 21 of four other
languages, for the corpus holds the source of PHP next to Laravel). 2 files fall back, 3 before, with no
loss row, 3 before. No PHP file falls back.

    RG_LOSSES=1 RG_AUDIT=1 rust-graph build corpus45/php --no-cache --frce-report

| Fallbacks | before | before, the PHP passes over the text off | now |
|:--|--:|--:|--:|
| PHP | 0 | 41 | 0 |
| C | 3 | 3 | 2 |
| Loss rows | 3 | 47 | 0 |

The 142 files and 54 rows that the tables of this folder gave until now were older than the baseline.

## What the 0 before was worth

Little. Passes over the text wrote the names of a line again, so that few could be missing. With them off,
41 PHP files fell back. They are gone, and nothing of their kind took their place: a scanner cuts a file
into tokens, both readers build one tree from them, and the facts are written from the tree. Every PHP file
parses with no error node.

Both readers write the same facts for every PHP file. Before, the two differed in 55,202 rows on these
files. An audited build and `--deep` took them from the grammar and the passes, any other build from the
line reader:

| PHP files | before, line reader | before, grammar | now |
|:--|--:|--:|--:|
| Classes | 1,709 | 1,750 | 1,767 |
| Functions | 16,302 | 18,555 | 18,528 |
| Rows of edges | 15,929 | 115,042 | 36,069 |
| Imports | 5,317 | 5,612 | 6,389 |
| Imports that lead to a file | 3,221 | 3,367 | 3,698 |

Most of the edges that are not there now were false: the line of a declaration counted as a call of what it
declares, and `$value` as one of a function `value`. The 17 classes that are new have no name. Of the 27
functions that are gone, 19 were closures counted twice and 8 a `fn` inside of a larger value.

A name is looked for as PHP does it: in the namespace, among what `use` brings in, in the class, its traits
and its parents, and by the declared type of a variable, a parameter or a property. `new A` leads to the
`__construct` of `A`.

The graph of an audited build of the PHP files is 24 MB, where it was 105 MB. That of a plain build is
24 MB as well, 17 MB before.

## What was wrong in C

`struct TAG(node) {` was taken for the head of a function, so `TAG(item) * next;` in its body was a product.
`uriparser/Uri.h` fell back for it.

## What remains

`php-src/ext/skeleton/skeleton.c` and `php_skeleton.h` are templates with `%HEADER%` in place of code, which
is not C.

## What the facts leave out

- What is outside of `<?php … ?>` is no code. That holds for the `@if (…)` and `{{ … }}` of a Blade template
  too: the names in them are not read. The grammar found some of these calls before.
- The short tag `<?` opens code before a blank, a comment or a variable. `<?if (…)` is taken for markup, as
  `<?xml` is.
- `f(...)`, which makes a closure of a function, names `f` and calls nothing.
- `$f($x)`, `$object->$name()` and `new $class` lead nowhere.
- A `fn` is a function of its own if it is assigned to a name, as every `function () { … }` is. Any other,
  such as an argument or the value of a key, is a value: what it calls belongs to the function around it.
- A variable of a type with more than one class, such as `A|B`, leads to no method.
- `composer.json` is not read: a namespace is known by the files that declare it.
