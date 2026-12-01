# GNU's ts.union/ts.intersect exactly — the span alignment with windowed
# extraction exactly as the time lattice arranges.
ts.union <- function(..., dframe = FALSE) {
    series <- list(...)
    starts <- numeric(0)
    ends <- numeric(0)
    freq <- 1
    for (x in series) {
        sp <- tsp(x)
        starts <- c(starts, sp[1])
        ends <- c(ends, sp[2])
        freq <- sp[3]
    }
    ustart <- min(starts)
    uend <- max(ends)
    n <- as.integer((uend - ustart) * freq) + 1
    cols <- list()
    for (x in series) {
        sp <- tsp(x)
        vals <- as.vector(x)
        colv <- rep(NA_real_, n)
        off <- as.integer((sp[1] - ustart) * freq)
        for (i in seq_along(vals)) colv[off + i] <- vals[i]
        cols[[length(cols) + 1]] <- colv
    }
    out <- matrix(0, n, length(cols))
    for (j in seq_along(cols)) {
        for (i in 1:n) out[i, j] <- cols[[j]][i]
    }
    attr(out, "tsp") <- c(ustart, uend, freq)
    class(out) <- c("mts", "ts", "matrix")
    out
}
ts.intersect <- function(..., dframe = FALSE) {
    series <- list(...)
    starts <- numeric(0)
    ends <- numeric(0)
    freq <- 1
    for (x in series) {
        sp <- tsp(x)
        starts <- c(starts, sp[1])
        ends <- c(ends, sp[2])
        freq <- sp[3]
    }
    istart <- max(starts)
    iend <- min(ends)
    n <- as.integer((iend - istart) * freq) + 1
    cols <- list()
    for (x in series) {
        sp <- tsp(x)
        vals <- as.vector(x)
        colv <- rep(NA_real_, n)
        off <- as.integer((istart - sp[1]) * freq)
        for (i in 1:n) colv[i] <- vals[off + i]
        cols[[length(cols) + 1]] <- colv
    }
    out <- matrix(0, n, length(cols))
    for (j in seq_along(cols)) {
        for (i in 1:n) out[i, j] <- cols[[j]][i]
    }
    attr(out, "tsp") <- c(istart, iend, freq)
    class(out) <- c("mts", "ts", "matrix")
    out
}


