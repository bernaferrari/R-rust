# GNU's poly exactly — the orthogonal polynomial arrangement over the
# Gram-Schmidt lattice exactly as contr.poly arranges.
poly <- function(x, degree = 1, simple = FALSE, ...) {
    n <- length(x)
    cols <- list()
    for (deg in 1:degree) {
        v <- x^deg
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        v <- v / sqrt(sum(v^2))
        if (sum(v * x^deg) < 0) v <- -v
        cols[[deg]] <- v
    }
    out <- matrix(0, n, degree)
    for (deg in 1:degree) {
        for (i in 1:n) out[i, deg] <- cols[[deg]][i]
    }
    out
}


