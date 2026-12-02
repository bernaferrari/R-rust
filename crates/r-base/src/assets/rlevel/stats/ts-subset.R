# GNU's ts subsetting lattice verbatim — the NextMethod strip leaving a
# plain vector for indexed selection exactly as the oracle arranges, the
# ts class rewrapping only when the row index is missing entirely.
`[.ts` <- function (x, i, j, drop = TRUE) {
    y <- NextMethod("[")
    if (missing(i))
	ts(y, start = start(x), frequency = frequency(x))
    else y
}

`[<-.ts` <- function (x, i, j, value) {
    y <- NextMethod("[<-")
    if (NROW(y) != NROW(x)) stop("only replacement of elements is allowed")
    y
}
