# GNU's ecdf exactly — the empirical distribution as a step function over
# the sorted unique lattice exactly as the constant-step arrangement
# arranges.
ecdf <- function(x) {
    xs <- sort(x)
    n <- length(xs)
    vals <- unique(xs)
    cum <- cumsum(tabulate(match(xs, vals))) / n
    f <- function(v) {
        out <- numeric(length(v))
        for (i in seq_along(v)) {
            if (is.na(v[i])) {
                out[i] <- v[i]
                next
            }
            idx <- sum(vals <= v[i])
            out[i] <- if (idx == 0) 0 else cum[idx]
        }
        out
    }
    attr(f, "knots") <- vals
    attr(f, "cum") <- cum
    class(f) <- c("ecdf", "stepfun", "function")
    f
}

