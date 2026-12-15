#!/bin/bash
# `&|` (zsh) and `&!` (bash) background a job and disown it: the pair is one
# `&` terminator, not a pipe with no command after it.
f() {
    sleep 1
} &|
g() { echo g; } &!
