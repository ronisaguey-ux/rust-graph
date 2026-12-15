#!/usr/bin/env bash
set -euo pipefail

usage() {
    echo "usage: $0 <root> [pattern]"
}

root=$1
pattern=${2:-"*"}

if [ ! -d "$root" ]; then
    usage
    exit 1
fi

count=0
for file in "$root"/$pattern; do
    [ -f "$file" ] || continue
    case "$file" in
        *.tmp) rm -f "$file" ;;
        *) count=$((count + 1)) ;;
    esac
done

printf '%d files\n' "$count"
