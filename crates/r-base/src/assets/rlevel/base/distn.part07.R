## GNU's rWishart upper-triangular Bartlett draw order.
rWishart <- function(n, df, Sigma) {
    if (!is.matrix(Sigma) || !is.double(Sigma) || nrow(Sigma) != ncol(Sigma)) stop("'scal' must be a square, real matrix")
    p <- nrow(Sigma)
    if (!p) stop("inconsistent degrees of freedom and dimension")
    scale <- suppressWarnings(chol(Sigma))
    if (any(!is.finite(diag(scale))) || any(diag(scale) <= 0)) stop("'scal' matrix is not positive-definite")
    df <- as.double(df)[1L]
    if (!is.finite(df) || df < p) stop("inconsistent degrees of freedom and dimension")
    n <- as.integer(n)[1L]; if (is.na(n) || n <= 0L) n <- 1L
    size <- as.double(p) * p
    vals <- numeric(n * size)
    for (i in seq_len(n)) {
        z <- matrix(0, p, p)
        for (j in seq_len(p)) {
            z[j, j] <- sqrt(rchisq(1L, df - j + 1))
            for (k in seq_len(j - 1L)) z[k, j] <- rnorm(1L)
        }
        a <- z %*% scale
        vals[(i - 1L) * size + seq_len(size)] <- as.vector(crossprod(a))
    }
    array(vals, c(p, p, n))
}

