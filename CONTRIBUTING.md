# Contributing

## CLA

Before a pull request can be merged, its author must sign the
[Contributor License Agreement](CLA.md). The CLA keeps the project dual
licensable: contributions stay available under AGPL-3.0 and the Owner may also
license them commercially.

To sign, comment on your pull request:

> I have read the CLA Document and I hereby sign the CLA

The CLA Assistant workflow checks every PR and records signatures in
`signatures/version1/cla.json` on the `cla-signatures` branch. Sign once and
later PRs from the same GitHub account pass automatically.

## Ground rules

- Keep the zero-crate rule: no new dependencies in `Cargo.toml`.
- A language change is a table row plus a fixture; a resolution strategy needs a
  test that fails without it.
- Run the test suite before opening the PR:

```bash
cargo test --features deep,parser
```
