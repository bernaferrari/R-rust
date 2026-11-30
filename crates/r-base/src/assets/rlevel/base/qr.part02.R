## the QR decomposition exactly as the Householder arrangement arranges
.qr_decompose <- function(A) {
    n <- nrow(A)
    Q <- diag(n)
    R <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) R[i, j] <- A[i, j]
    for (k in 1:(n - 1)) {
        x <- R[k:n, k]
        nx <- sqrt(sum(x^2))
        if (nx < 1e-300) next
        signx <- if (x[1] >= 0) 1 else -1
        u <- x
        u[1] <- u[1] + signx * nx
        nu <- sqrt(sum(u^2))
        if (nu < 1e-300) next
        u <- u / nu
        m <- length(u)
        for (j in k:n) {
            d <- 2 * sum(u * R[k:n, j])
            for (t in 1:m) R[k + t - 1, j] <- R[k + t - 1, j] - d * u[t]
        }
        for (i in 1:n) {
            d <- 2 * sum(u * Q[i, k:n])
            for (t in 1:m) Q[i, k + t - 1] <- Q[i, k + t - 1] - d * u[t]
        }
    }
    list(Q = Q, R = R)
}

