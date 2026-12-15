#!/bin/bash
# `function f() { … }`: the parens are optional after the keyword, and the
# one-pass reader names `f` a FUNCTION_NAME when they follow it.
function plain() {
    echo plain
}

function with_space () {
    echo spaced
}

function no_parens {
    echo bare
}
