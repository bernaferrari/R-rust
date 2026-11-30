# GNU's chol exactly — the Cholesky factor exactly as the columnwise
# arrangement arranges.
chol <- function(x, ...) {
    n <- nrow(x)
    R <- matrix(0, n, n)
    for (j in 1:n) {
        for (i in 1:j) {
            acc <- x[i, j]
            if (i > 1) {
                for (k in 1:(i - 1)) acc <- acc - R[k, i] * R[k, j]
            }
            if (i == j) {
                R[i, j] <- sqrt(acc)
            } else {
                R[i, j] <- acc / R[i, i]
            }
        }
    }
    R
}

# GNU's chol2inv exactly — the inverse from the Cholesky factor exactly as
# the backsolve arrangement arranges.
chol2inv <- function(x, ...) {
    n <- nrow(x)
    Ri <- matrix(0, n, n)
    for (j in 1:n) {
        for (i in j:1) {
            if (i == j) {
                Ri[i, j] <- 1 / x[i, i]
            } else {
                acc <- 0
                for (k in (i + 1):j) acc <- acc + x[i, k] * Ri[k, j]
                Ri[i, j] <- -acc / x[i, i]
            }
        }
    }
    Ri %*% t(Ri)
}

