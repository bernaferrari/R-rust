# GNU's symmetric eigenvalue arrangement exactly — cyclic Jacobi rotation
# with the sweeps converging the off-diagonal exactly as the classical
# arrangement arranges.
.eigen_symmetric_values <- function(A) {
    n <- nrow(A)
    a <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) a[i, j] <- A[i, j]
    for (sweep in 1:100) {
        off <- 0
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) off <- off + a[p, q]^2
        }
        if (off < 1e-24) break
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) {
                if (abs(a[p, q]) > 1e-14) {
                    theta <- (a[q, q] - a[p, p]) / (2 * a[p, q])
                    tt <- sign(theta) / (abs(theta) + sqrt(theta^2 + 1))
                    if (theta == 0) tt <- 1
                    c <- 1 / sqrt(tt^2 + 1)
                    s <- tt * c
                    for (k in 1:n) {
                        akp <- a[k, p]
                        akq <- a[k, q]
                        a[k, p] <- c * akp - s * akq
                        a[k, q] <- s * akp + c * akq
                    }
                    for (k in 1:n) {
                        apk <- a[p, k]
                        aqk <- a[q, k]
                        a[p, k] <- c * apk - s * aqk
                        a[q, k] <- s * apk + c * aqk
                    }
                }
            }
        }
    }
    out <- numeric(n)
    for (i in 1:n) out[i] <- a[i, i]
    out
}

