# GNU's cov2cor exactly — scaling by the diagonal standard deviations
# exactly as the arrangement arranges.
cov2cor <- function(V, ...) {
    n <- nrow(V)
    out <- matrix(0, n, n)
    sds <- numeric(n)
    for (i in 1:n) sds[i] <- sqrt(V[i, i])
    for (i in 1:n) {
        for (j in 1:n) out[i, j] <- V[i, j] / (sds[i] * sds[j])
    }
    out
}

