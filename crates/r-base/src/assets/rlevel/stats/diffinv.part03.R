# GNU's toeplitz exactly — the first column arrangement exactly as the
# circulant indexing arranges.
toeplitz <- function(x) {
    n <- length(x)
    out <- matrix(0, n, n)
    for (i in 1:n) {
        for (j in 1:n) {
            out[i, j] <- x[abs(i - j) + 1]
        }
    }
    out
}
