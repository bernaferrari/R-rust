# GNU's toeplitz2 exactly — the T[i,j] = x[n - j + i] arrangement.
toeplitz2 <- function(x, n, ...) {
    out <- matrix(0, n, n)
    for (i in 1:n) {
        for (j in 1:n) out[i, j] <- x[n - j + i]
    }
    out
}

