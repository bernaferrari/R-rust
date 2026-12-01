# GNU's window replacement exactly — the tsp-windowed subassignment
# exactly as the arrangement arranges.
`window<-` <- function(x, start, end, value) {
    sp <- attr(x, "tsp")
    s0 <- sp[1]
    idx <- seq_along(as.vector(x))
    si <- as.integer(start - s0) + 1
    ei <- as.integer(end - s0) + 1
    vals <- as.vector(x)
    vi <- 1
    nv <- length(value)
    for (i in si:ei) {
        vals[i] <- value[((vi - 1) %% nv) + 1]
        vi <- vi + 1
    }
    attr(vals, "tsp") <- sp
    class(vals) <- class(x)
    vals
}
# GNU's window exactly — the frequency-scaled extent arrangement, missing
# bounds reading the series' own endpoints exactly as the ts lattice arranges.
window <- function(x, start, end, ...) {
    sp <- attr(x, "tsp")
    freq <- sp[3]
    if (missing(start)) start <- sp[1]
    if (missing(end)) end <- sp[2]
    # GNU's length-two time lattice exactly — c(year, period) reading as
    # the fractional time exactly as the ts arrangement composes it.
    if (length(start) > 1) start <- start[1] + (start[2] - 1) / freq
    if (length(end) > 1) end <- end[1] + (end[2] - 1) / freq
    si <- round((start - sp[1]) * freq) + 1
    ei <- round((end - sp[1]) * freq) + 1
    vals <- as.vector(x)[si:ei]
    attr(vals, "tsp") <- c(start, end, freq)
    class(vals) <- "ts"
    vals
}


