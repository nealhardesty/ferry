# Prints `make help` from the "## description" and "##@ Group" comments in
# the Makefile and mk/*.mk. Groups with the same name are merged; groups and
# targets keep the order in which they are first seen.

BEGIN {
    FS = ":.*## "
    ngroups = 0
    current = "General"
}

/^##@ / {
    current = substr($0, 5)
    next
}

/^[a-zA-Z0-9_-]+:.*## / {
    if (!(current in seen)) {
        seen[current] = 1
        order[++ngroups] = current
    }
    count[current]++
    names[current, count[current]] = $1
    texts[current, count[current]] = $2
}

END {
    printf "Ferry: every task in this repository is a make target.\n"
    for (g = 1; g <= ngroups; g++) {
        group = order[g]
        printf "\n\033[1m%s\033[0m\n", group
        for (i = 1; i <= count[group]; i++)
            printf "  \033[36m%-24s\033[0m %s\n", names[group, i], texts[group, i]
    }
}
