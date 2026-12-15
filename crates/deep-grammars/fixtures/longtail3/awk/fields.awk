# Sum a whitespace-separated report and remember the last value per name.
BEGIN {
    FS = " "
    total = 0
}

function to_number(text) {
    if (text ~ "^[0-9]+$") {
        return text + 0
    }
    return 0
}

NF >= 2 {
    value = to_number($2)
    total = total + value
    last[$1] = value
}

END {
    for (name in last) {
        printf "%s\t%d\n", name, last[name]
    }
    print total
}
