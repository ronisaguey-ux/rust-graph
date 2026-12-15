#!/usr/bin/env python3
"""Prove the per-language split of src/deep_facts/mod.rs lost no code.

Compares the function names defined in the pre-split mod.rs backup with the
names defined anywhere in src/deep_facts/*.rs today. Every name the backup
defines must appear in the new tree exactly as often as it did in the backup:
fewer means a function was lost by the split, more means one definition was
copied into two files. Line counts per file show where the backup's lines went.

Usage: scripts/check_split_integrity.py [backup.rs]
"""
import collections
import pathlib
import re
import sys

DEFAULT_BACKUP = pathlib.Path("/tmp/opencode/mod.rs.bak-pre-split")
TREE = pathlib.Path(__file__).resolve().parent.parent / "src" / "deep_facts"

# A definition at the start of a line, with the modifiers Rust allows before
# the keyword. Comments, strings and calls ("fn(") do not match.
FN = re.compile(
    r"^\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:default\s+)?(?:async\s+)?(?:const\s+)?"
    r"(?:unsafe\s+)?(?:extern\s+\"[^\"]*\"\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)"
)


def functions(path):
    """(name, line) for every function defined in the file."""
    found = []
    for number, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
        match = FN.match(line)
        if match:
            found.append((match.group(1), number))
    return found


def main():
    backup_path = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_BACKUP
    if not backup_path.is_file():
        print(f"backup not found: {backup_path}")
        return 2
    backup = functions(backup_path)
    backup_lines = len(backup_path.read_text(errors="replace").splitlines())

    current = []
    per_file = {}
    for path in sorted(TREE.glob("*.rs")):
        lines = len(path.read_text(errors="replace").splitlines())
        found = functions(path)
        per_file[path.name] = (lines, found)
        current.extend((name, path.name, line) for name, line in found)

    old = collections.Counter(name for name, _ in backup)
    new = collections.Counter(name for name, _, _ in current)

    missing = []
    for name, count in old.items():
        if new[name] < count:
            lines = [line for n, line in backup if n == name]
            missing.append((name, count, new[name], lines))
    # A duplicate is a name the backup already had that the split tree now
    # defines more often. A name the backup never had is a later addition, not
    # a duplicate, and is only counted.
    duplicated = []
    for name, count in new.items():
        if old.get(name, 0) and count > old[name]:
            where = [(f, line) for n, f, line in current if n == name]
            duplicated.append((name, old[name], count, where))
    added = sum(1 for name in new if name not in old)

    print(f"backup:  {backup_path} - {len(backup)} functions, {backup_lines} lines")
    print(f"current: {TREE} - {len(current)} functions")
    print()
    print("lines per file:")
    total = 0
    for name, (lines, found) in per_file.items():
        total += lines
        print(f"  {name:24} {lines:6} lines  {len(found):5} functions")
    print(f"  {'total':24} {total:6} lines  {len(current):5} functions")
    print(f"  {'growth since backup':24} {total - backup_lines:+6} lines")
    print()
    if missing:
        print(f"MISSING ({len(missing)}):")
        for name, count, found, lines in missing:
            print(f"  fn {name}: {count} in backup, {found} now (old lines {lines})")
    if duplicated:
        print(f"DUPLICATED ({len(duplicated)}):")
        for name, count, found, where in duplicated:
            print(f"  fn {name}: {count} in backup, {found} now at {where}")
    print(f"added since backup: {added} functions (names the backup never had)")
    if missing or duplicated:
        print()
        print("VERDICT: FAILED - the split did not preserve the function set")
        return 1
    print("VERDICT: OK - every backup function appears exactly as often in the split tree")
    return 0


if __name__ == "__main__":
    sys.exit(main())
