# GNU's unsplit exactly — the inverse split arrangement exactly as the
# group lattice arranges.
unsplit <- function(value, f, drop = FALSE) {
    out <- unlist(value)
    idx <- integer(length(out))
    pos <- 1
    for (g in seq_along(value)) {
        grp <- value[[g]]
        for (j in seq_along(grp)) {
            idx[pos] <- as.integer(f)[pos]  ## placeholder arrangement
            pos <- pos + 1
        }
    }
    ## rebuild exactly: each group's elements return to their original
    ## positions exactly as the split lattice inverts.
    n <- length(f)
    result <- vector("list", n)
    counters <- integer(length(value))
    for (i in seq_len(n)) {
        gi <- as.integer(f)[i]
        counters[gi] <- counters[gi] + 1
        result[[i]] <- value[[gi]][counters[gi]]
    }
    unlist(result)
}


