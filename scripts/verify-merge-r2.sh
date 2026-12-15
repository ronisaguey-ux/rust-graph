#!/usr/bin/env bash
# verify-merge-r2.sh - round-end verification for the merge/r2 consolidation.
#
# Runs, in one worktree:
#   1. cargo check -p rust-graph --features deep,parser      (pass/fail)
#   2. the longtail, longtail2, longtail3 (when present) and deep-grammars lib
#      tests with --no-fail-fast, everything into $LOG
#   3. only the failing test names, grouped per language, plus the summary lines
#
# Safe from anywhere; the worktree is the only path argument.
#
#   verify-merge-r2.sh <worktree>               run locally
#   verify-merge-r2.sh --box <worktree>         rsync to the vast box and run there
#   verify-merge-r2.sh --parse-only <log>       only step 3, on an existing log
#
# Box mode uses $HOME/.ssh/vast_ed25519 and root@ssh9.vast.ai:11700, and lands
# in /root/rg/merge-r2 (shared box: never clean other lanes' targets).
set -u

LOG=/tmp/opencode/verify-merge-r2.log
SSHOPTS="-o StrictHostKeyChecking=no -o ConnectTimeout=15 -i $HOME/.ssh/vast_ed25519 -p 11700"
REMOTE=root@ssh9.vast.ai
RDIR=/root/rg/merge-r2
FEATURES=deep,parser

usage() {
    sed -n '2,17p' "$0" | sed 's/^# \{0,1\}//'
}

# The language a test name belongs to, when the name says it.
map_language() {
    local name=$1 code
    case "$name" in
        longtail_*)              echo "fixtures (all languages)"; return ;;
        deep::*)                 echo "deep runtime (all languages)"; return ;;
        facts_*|*_facts_*)
            code=${name#*facts_}; code=${code%%_*}
            case "$code" in
                c|cpp|cs|js|ts|tsx|py|php|rb|go|rs|java|kt|swift|hs|erl|tcl|sh|lua|sol|zig|d|pas|ml|clj|scala|groovy|cobol|fortran|awk|nim|json|ex|exs|m|mm|pl|pm|r|jl|cr|v|sv|dart|gd|nu|tf|proto|sql|bash) echo "$code"; return ;;
            esac
            ;;
    esac
    # A name that spells a language is that language's test.
    case "$name" in
        *python*) echo py; return ;;
        *javascript*|*jsx*) echo js; return ;;
        *haskell*) echo hs; return ;;
        *erlang*) echo erl; return ;;
        *tcl*) echo tcl; return ;;
        *perl*) echo perl; return ;;
        *shell*|*bash*) echo sh; return ;;
        *php*) echo php; return ;;
        *ruby*) echo rb; return ;;
        *csharp*|*c_sharp*) echo cs; return ;;
        *kotlin*) echo kt; return ;;
        *swift*) echo swift; return ;;
        *java*) echo java; return ;;
        *lua*) echo lua; return ;;
        *zig*) echo zig; return ;;
        *pascal*) echo pas; return ;;
        *scala*) echo scala; return ;;
        *groovy*) echo groovy; return ;;
        *clojure*) echo clj; return ;;
        *cobol*) echo cobol; return ;;
        *fortran*) echo fortran; return ;;
        *awk*) echo awk; return ;;
        *solidity*) echo sol; return ;;
        *nim*) echo nim; return ;;
        *json*) echo json; return ;;
    esac
    echo "unmapped"
}

# Step 3: only failing test names, grouped per language, and the summary lines.
parse_log() {
    local log=$1 line name lang
    if [ ! -f "$log" ]; then
        echo "verify-merge-r2: no log at $log" >&2
        return 2
    fi
    echo "FAILING TESTS (grouped by language)"
    {
        while IFS= read -r line; do
            case "$line" in
                "test "*" ... FAILED"*)
                    name=${line#test }
                    name=${name%% *}
                    lang=$(map_language "$name")
                    printf '%s\t%s\n' "$lang" "$name"
                    ;;
            esac
        done < "$log"
    } | sort | awk -F'\t' '{
        if ($1 != prev) { print "  " $1 ":"; prev = $1 }
        print "    " $2
    }'
    # awk prints nothing for an empty stream: say so explicitly.
    if ! grep -qE '^test .* \.\.\. FAILED' "$log"; then
        echo "  none"
    fi
    echo
    echo "SUMMARIES"
    if grep -qE '^test result:' "$log"; then
        grep -E '^test result:' "$log" | sed 's/^/  /'
    else
        echo "  none"
    fi
}

run_local() {
    local wt=$1
    (
        cd "$wt" || exit 2
        echo "== cargo check -p rust-graph --features $FEATURES"
        if cargo check -p rust-graph --features "$FEATURES"; then
            echo "CHECK: PASS"
        else
            echo "CHECK: FAIL (exit $?)"
        fi
        echo
        echo "== tests (--no-fail-fast)"
        local args=(-p deep-grammars --lib --no-fail-fast)
        for test in longtail longtail2 longtail3; do
            if [ -f "crates/deep-grammars/tests/$test.rs" ]; then
                args+=(--test "$test")
            else
                echo "note: crates/deep-grammars/tests/$test.rs is not in this tree, skipped"
            fi
        done
        cargo test "${args[@]}"
    ) 2>&1 | tee "$LOG"
}

run_box() {
    local wt=$1
    rsync -az --delete --exclude target --exclude .git -e "ssh $SSHOPTS" "$wt/" "$REMOTE:$RDIR/" || {
        echo "verify-merge-r2: rsync to the box failed" >&2
        return 1
    }
    ssh $SSHOPTS "$REMOTE" "cd $RDIR && export PATH=/root/.cargo/bin:\$PATH CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=cc TOKEN_CONDOM=0 && \
        echo '== cargo check -p rust-graph --features $FEATURES' && \
        { cargo check -p rust-graph --features $FEATURES && echo 'CHECK: PASS' || echo 'CHECK: FAIL'; } && \
        echo && echo '== tests (--no-fail-fast)' && \
        cargo test -p deep-grammars --lib --no-fail-fast && \
        cargo test -p deep-grammars --test longtail --no-fail-fast; \
        for t in longtail2 longtail3; do [ -f crates/deep-grammars/tests/\$t.rs ] && cargo test -p deep-grammars --test \$t --no-fail-fast; done; true" 2>&1 | tee "$LOG"
}

main() {
    local box=0 parse_only="" wt=""
    while [ $# -gt 0 ]; do
        case "$1" in
            --box) box=1 ;;
            --parse-only)
                [ $# -ge 2 ] || { echo "verify-merge-r2: --parse-only needs a log" >&2; return 2; }
                parse_only=$2; shift ;;
            -h|--help) usage; return 0 ;;
            --*) echo "verify-merge-r2: unknown option $1" >&2; usage >&2; return 2 ;;
            *) wt=$1 ;;
        esac
        shift
    done
    if [ -n "$parse_only" ]; then
        parse_log "$parse_only"
        return
    fi
    [ -n "$wt" ] || { usage >&2; return 2; }
    [ -f "$wt/Cargo.toml" ] || { echo "verify-merge-r2: $wt is not a rust-graph worktree" >&2; return 2; }
    if [ "$box" = 1 ]; then
        run_box "$wt"
    else
        run_local "$wt"
    fi
    echo
    parse_log "$LOG"
}

main "$@"
