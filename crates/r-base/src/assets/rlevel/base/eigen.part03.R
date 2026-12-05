# GNU's symmetric eigendecomposition exactly — cyclic Jacobi rotations
# accumulating the eigenvector matrix exactly as the arrangement arranges.
.eigen_symmetric <- function(A) {
    n <- nrow(A)
    if (n == 1L) {
        return(list(values = as.double(A[1L, 1L]), vectors = matrix(1, 1L, 1L)))
    }
    a <- matrix(0, n, n)
    for (i in 1:n) for (j in 1:n) a[i, j] <- A[i, j]
    V <- diag(n)
    scale <- max(abs(a))
    if (scale == 0) {
        return(list(values = rep(0, n), vectors = V))
    }
    tol_off <- (scale * 1e-16)^2
    tol_entry <- scale * 1e-16
    for (sweep in 1:100) {
        off <- 0
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) off <- off + a[p, q]^2
        }
        if (off <= tol_off) break
        for (p in 1:(n - 1)) {
            for (q in (p + 1):n) {
                if (abs(a[p, q]) > tol_entry) {
                    theta <- (a[q, q] - a[p, p]) / (2 * a[p, q])
                    tt <- sign(theta) / (abs(theta) + sqrt(theta^2 + 1))
                    if (theta == 0) tt <- 1
                    cc <- 1 / sqrt(tt^2 + 1)
                    ss <- tt * cc
                    for (k in 1:n) {
                        akp <- a[k, p]
                        akq <- a[k, q]
                        a[k, p] <- cc * akp - ss * akq
                        a[k, q] <- ss * akp + cc * akq
                    }
                    for (k in 1:n) {
                        apk <- a[p, k]
                        aqk <- a[q, k]
                        a[p, k] <- cc * apk - ss * aqk
                        a[q, k] <- ss * apk + cc * aqk
                    }
                    for (k in 1:n) {
                        vkp <- V[k, p]
                        vkq <- V[k, q]
                        V[k, p] <- cc * vkp - ss * vkq
                        V[k, q] <- ss * vkp + cc * vkq
                    }
                }
            }
        }
    }
    values <- numeric(n)
    for (i in 1:n) values[i] <- a[i, i]
    list(values = values, vectors = V)
}

