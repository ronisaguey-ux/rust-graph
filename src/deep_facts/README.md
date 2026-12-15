# Deep facts readers

One reader per language, each in its own file. `extract(root, tree, lang)` in
`mod.rs` is the entry point: it builds a `Walker`, runs the shared walk, then
calls that language's augment passes.

## Layout

- `mod.rs` - the shared `Walker<'a>`, the walk itself and the helpers every
  language calls (`form`, `path_of`, `arguments`, ...), the per-language
  `Kinds` tables behind `kinds(lang)`, `tag(lang)`, and the dispatch at the end
  of `extract()`.
- `<language>.rs` - one file per language (`python.rs`, `php.rs`, `dart.rs`,
  ...), each an `impl<'a> Walker<'a>` block holding that language's walk arms
  and `augment_*` passes.
- `c_family.rs` - C, C++ and Objective-C on purpose: they share one walk and
  one reader, and only their node tables differ.
- `go.rs` - Go and Java, plus declaration and value helpers the shared arms
  reuse.
- `lane3.rs` - the Pascal and Swift fallback readers.

## The rule

A change for one language stays in that language's file. The shared files are
`mod.rs` and the grouping files above, and only for what they already group:
never edit another language's reader to fix yours, and never revert another
lane's edit.

## Adding a language

1. `mod <name>;` in `mod.rs`.
2. `impl<'a> Walker<'a> { ... }` in `<name>.rs` - the walk arms and any
   `augment_<name>` pass.
3. An `if lang == Lang::<Name> { walker.augment_<name>(); }` arm in `extract()`.
4. If the CST can read it, a `Kinds` table for `kinds(lang)` and a tag in
   `tag(lang)`; a language without a table still gets its module symbol.