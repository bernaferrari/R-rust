# GNU's cov.wt exactly — the weighted covariance arrangement exactly as
# the unbiased lattice arranges.
cov.wt <- function(x, wt = rep(1, nrow(x)), ...) {
    n <- nrow(x)
    nc <- ncol(x)
    wt <- rep(1, n)
    wsum <- sum(wt)
    ctr <- numeric(nc)
    for (j in 1:nc) {
        acc <- 0
        for (i in 1:n) acc <- acc + wt[i] * x[i, j]
        ctr[j] <- acc / wsum
    }
    cv <- matrix(0, nc, nc)
    for (a in 1:nc) {
        for (b in 1:nc) {
            acc <- 0
            for (i in 1:n) acc <- acc + wt[i] * (x[i, a] - ctr[a]) * (x[i, b] - ctr[b])
            cv[a, b] <- acc / (wsum - 1)
        }
    }
    list(cov = cv, center = ctr, n.obs = n)
}

