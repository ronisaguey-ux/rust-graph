#!/usr/bin/env python3
"""readers_doc.py — write `docs/READERS.md` from the coverage tables.

Each table-driven reader test (`tests/js_coverage.rs`, `tests/ts_coverage.rs`,
`tests/python_coverage.rs`) holds every construct it claims as a row in a
`COVERAGE` array, and every construct it cannot read yet as a row in
`KNOWN_GAPS`. A document typed by hand beside those tables drifts on the first
construct that is added or closed, and a document that overstates coverage is
worse than none, because it is the thing a reader of the repo trusts.

This reads the tables as source and writes the claims, and `--check` exits 1
when the document on disk is not the one the tables describe:

    python3 tools/readers_doc.py            # write docs/READERS.md
    python3 tools/readers_doc.py --check    # fail if the document is stale

The reverse direction — a construct in the document that no test claims — is
checked by `tests/readers_doc.rs`, which reads both sides.
"""
from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).parent.parent
DOC = ROOT / "docs" / "READERS.md"
CONSTRUCTS = ROOT / "tools" / "baselines" / "constructs.json"
FIXES = ROOT / "tools" / "construct_fixes.json"
TABLES = (
    ("JavaScript", "tests/js_coverage.rs"),
    ("TypeScript", "tests/ts_coverage.rs"),
    ("Python", "tests/python_coverage.rs"),
    ("Rust", "tests/rust_coverage.rs"),
)
PROSE = (
    (
        "The C family",
        "tests/c_family_reader.rs",
        "C, C++, Java, C#, Go, Kotlin, Scala and Swift read through one walk and one",
    ),
    (
        "Go and Java",
        "tests/facts_go_java.rs",
        "the facts a Go or Java file must produce, asserted by named tests",
    ),
)

# Not anchored to the line: a table may write its first tuple as `&[(` with
# the string on the next line, and an anchored match dropped that whole row.
TUPLE_START = re.compile(r"\(\s*\"((?:[^\"\\]|\\.)*)\"")


ESCAPE = re.compile(r"\\(u\{([0-9a-fA-F]{1,6})\}|u([0-9a-fA-F]{4})|x([0-9a-fA-F]{2})|n|t|r|0|\\|\"|')")
NAMED = {"n": "\n", "t": "\t", "r": "\r", "0": "\0", "\\": "\\", '"': '"', "'": "'"}


def unescape(text: str) -> str:
    """Decode the escapes a Rust literal carries, and leave the rest alone.

    `text.encode().decode("unicode_escape")` reads the whole string as latin-1,
    so a construct whose prose carries a non-ASCII character — the `…` in
    `keyof import(…).S` — reached the document as mojibake. Only escapes are
    decoded here; every other character is copied as the test wrote it.
    """

    def one(match: re.Match[str]) -> str:
        brace, wide, narrow = match.group(2), match.group(3), match.group(4)
        if brace or wide or narrow:
            return chr(int(brace or wide or narrow, 16))
        return NAMED[match.group(0)[1]]

    return ESCAPE.sub(one, text)


def block(source: str, name: str) -> str | None:
    marker = f"const {name}:"
    start = source.find(marker)
    if start < 0:
        return None
    rest = source[start:]
    open_index = rest.find("= &")
    if open_index < 0:
        return None
    open_index = rest.find("[", open_index)
    if open_index < 0:
        return None
    # Bracket depth, not a search for `\n];`: a table may open its array on
    # the same line as `&[(` and close as `)];`, and an empty table closes as
    # `&[];`. A line-based search ran past both and dropped the whole table.
    depth = 0
    in_string = False
    escaped = False
    for index in range(open_index, len(rest)):
        ch = rest[index]
        if in_string:
            if escaped:
                escaped = False
            elif ch == "\\":
                escaped = True
            elif ch == '"':
                in_string = False
        elif ch == '"':
            in_string = True
        elif ch == "[":
            depth += 1
        elif ch == "]":
            depth -= 1
            if depth == 0:
                return rest[: index + 1]
    return None


def constructs(path: Path, name: str) -> list[str]:
    source = (ROOT / path).read_text()
    body = block(source, name)
    if body is None:
        return []
    return [unescape(match.group(1)) for match in TUPLE_START.finditer(body)]


def rust_constructs() -> list[tuple[str, int, str, str]]:
    """`(code, rust count, also lost in, fixed in)` for every code the sweep saw.

    The list is the other direction from the coverage tables: those say what a
    construct *is*, this says which disagreement is still costing Rust files and
    which module owns it. A code with no entry in `construct_fixes.json` has no
    owner, and `tools/construct_report.py --check` is the gate that refuses it —
    the document must not present an unowned code as if somebody owned it, so the
    row says so instead.
    """
    if not CONSTRUCTS.exists():
        return []
    record = json.loads(CONSTRUCTS.read_text())
    fixes = json.loads(FIXES.read_text()) if FIXES.exists() else {}
    rows = []
    for code, row in record.get("codes", {}).items():
        count = int(row.get("rust", row.get("rus", 0)) or 0)
        if count <= 0:
            continue
        elsewhere = ", ".join(
            f"{name} {row[key]}" for name, key in (("js", "js"), ("ts", "ts"), ("python", "python")) if row.get(key)
        )
        owner = fixes.get(code, {}) if isinstance(fixes, dict) else {}
        module = owner.get("fixed_in") or owner.get("module") or "unowned"
        rows.append((code, count, elsewhere or "—", module))
    rows.sort(key=lambda row: (-row[1], row[0]))
    return rows


def render() -> str:
    lines = [
        "# Readers — what each one claims",
        "",
        "Two readers read a source file: the one-pass lexer, and the CST reader behind",
        "`--deep`. A construct is *covered* when both readers produce the same facts and",
        "the guard has nothing to fall back for; a construct in the gap list is asserted",
        "*to disagree*, so closing it without moving the row fails the suite.",
        "",
        "This file is generated by `tools/readers_doc.py` from the coverage tables in",
        "`tests/`. `tests/readers_doc.rs` checks it in both directions: every construct a",
        "test claims is listed here, and every listed construct is claimed by a test.",
        "",
    ]
    for language, path in TABLES:
        covered = constructs(Path(path), "COVERAGE")
        gaps = constructs(Path(path), "KNOWN_GAPS")
        lines += [f"## {language} — `{path}`", "", f"Covered ({len(covered)}):", ""]
        lines += [f"- {name}" for name in covered] or ["- nothing claimed yet"]
        lines += ["", f"Known gaps ({len(gaps)}):", ""]
        lines += [f"- {name}" for name in gaps] or ["- none: every construct the table claims reads the same on both paths"]
        # A row that can only be compared through `loses_in` is still a construct a
        # test claims; leaving it out of this list published a coverage claim no
        # document carried, and `tests/readers_doc.rs` reads it back as claimed.
        line_rows = constructs(Path(path), "LINE_ROWS")
        if line_rows:
            lines += ["", f"Rows the guard excuses by reading its line ({len(line_rows)}):", ""]
            lines += [f"- {name}" for name in line_rows]
        lines.append("")
    constructs_rows = rust_constructs()
    if constructs_rows:
        lines += [
            "## Rust constructs still falling back, and where they are fixed",
            "",
            "Generated from `tools/baselines/constructs.json`, the same record",
            "`docs/RUST_CONSTRUCTS.md` and `tools/construct_report.py --check` read. A code",
            "two languages share is one disagreement, so its owner is a module both",
            "readers go through, never a per-language guard.",
            "",
            "| construct code | rust files | also falling back in | fixed in |",
            "| --- | ---: | --- | --- |",
        ]
        lines += [f"| `{code}` | {count} | {elsewhere} | `{module}` |" for code, count, elsewhere, module in constructs_rows]
        lines.append("")
    lines += ["## Languages claimed by named tests", ""]
    lines += [f"- **{language}** (`{path}`): {claim}." for language, path, claim in PROSE]
    lines += [
        "",
        "## What neither reader claims",
        "",
        "Every other language in the 45-language corpus has a one-pass reader only; its",
        "files carry no CST facts and cannot fall back, because nothing is compared. See",
        "`docs/corpus45-table.md`, which is generated from the corpus by",
        "`tools/corpus_table.py`.",
        "",
    ]
    return "\n".join(lines)


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true", help="compare, do not write")
    args = parser.parse_args(argv)
    text = render()
    if args.check:
        if not DOC.exists() or DOC.read_text() != text:
            print(f"readers_doc: {DOC} is stale; run tools/readers_doc.py", file=sys.stderr)
            return 1
        print(f"readers_doc: {DOC} matches the coverage tables")
        return 0
    DOC.parent.mkdir(parents=True, exist_ok=True)
    DOC.write_text(text)
    print(f"wrote {DOC}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
