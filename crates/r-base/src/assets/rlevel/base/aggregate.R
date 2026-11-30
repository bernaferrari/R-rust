# GNU's aggregate.ts exactly — the frequency-grouped aggregation exactly
# as the arrangement arranges.
aggregate.ts <- function(x, nfrequency = 1, FUN = sum, ...) {
    sp <- attr(x, "tsp")
    of <- sp[3]
    vals <- as.vector(x)
    ratio <- as.integer(of / nfrequency)
    ngroup <- length(vals) %/% ratio
    out <- numeric(ngroup)
    for (gi in 1:ngroup) {
        seg <- vals[((gi - 1) * ratio + 1):(gi * ratio)]
        out[gi] <- FUN(seg)
    }
    attr(out, "tsp") <- c(sp[1], sp[1] + (ngroup - 1) / nfrequency, nfrequency)
    class(out) <- "ts"
    out
}


# GNU's aggregate.data.frame exactly — the split-apply arrangement exactly
# as the lattice arranges.
aggregate.data.frame <- function(x, by, FUN, ...) {
    groupcol <- by[[1]]
    vals <- x[[1]]
    groups <- unique(groupcol)
    out <- numeric(0)
    for (g in groups) {
        sel <- groupcol == g
        out <- c(out, FUN(vals[sel]))
    }
    ans <- list(out)
    names(ans) <- names(x)
    class(ans) <- "data.frame"
    ans
}
aggregate <- function(x, ...) UseMethod("aggregate")


# GNU's aggregate.default exactly — the grouped data frame arrangement
# exactly as the lattice arranges.
aggregate.default <- function(x, by, FUN, ...) {
    groupcol <- by[[1]]
    groups <- unique(groupcol)
    out <- numeric(0)
    for (g in groups) {
        sel <- groupcol == g
        out <- c(out, FUN(x[sel]))
    }
    ans <- list(groups, out)
    names(ans) <- c(names(by), "x")
    class(ans) <- "data.frame"
    attr(ans, "row.names") <- seq_along(groups)
    ans
}


