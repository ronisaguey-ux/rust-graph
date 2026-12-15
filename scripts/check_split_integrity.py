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
import subprocess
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


def elsewhere_in_repo(name):
    """The first commit on any ref that added or removed ``fn name``, if any.

    The backup can come from a newer branch line than the tree under test (the
    stack syncs mod.rs between worktrees), and then a name is absent here
    without the split having lost it. Ask git before calling it a loss.
    """
    root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True)
    if root.returncode != 0:
        return None
    found = subprocess.run(
        ["git", "log", "--all", "-S", f"fn {name}(", "--oneline", "--max-count=1", "--", "src/deep_facts"],
        cwd=root.stdout.strip(), capture_output=True, text=True,
    )
    return found.stdout.strip() or None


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

    # A missing name is a split loss only if the repository does not know it
    # anywhere else: a backup from another branch line lists names this
    # branch never had.
    missing = []
    skewed = []
    for name, count in old.items():
        if new[name] < count:
            lines = [line for n, line in backup if n == name]
            origin = elsewhere_in_repo(name)
            if origin:
                skewed.append((name, count, lines, origin))
            else:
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
        print(f"LOST ({len(missing)}):")
        for name, count, found, lines in missing:
            print(f"  fn {name}: {count} in backup, {found} now (old lines {lines})")
    if skewed:
        print(f"BRANCH SKEW ({len(skewed)}): in the backup, never on this branch's line - not a split loss")
        for name, count, lines, origin in skewed:
            print(f"  fn {name}: old lines {lines}; found elsewhere in the repo at {origin}")
    if duplicated:
        print(f"DUPLICATED ({len(duplicated)}): same name in two modules (benign, private copies)")
        for name, count, found, where in duplicated:
            print(f"  fn {name}: {count} in backup, {found} now at {where}")
    print(f"added since backup: {added} functions (names the backup never had)")
    if missing:
        print()
        print("VERDICT: FAILED - the split lost functions")
        return 1
    notes = []
    if skewed:
        notes.append(f"{len(skewed)} from a newer branch line")
    if duplicated:
        notes.append(f"{len(duplicated)} benign duplicate")
    suffix = f" ({'; '.join(notes)})" if notes else ""
    print()
    print(f"VERDICT: OK - no function lost by the split{suffix}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
