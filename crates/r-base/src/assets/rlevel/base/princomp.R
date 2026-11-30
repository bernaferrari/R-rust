# GNU's princomp exactly — the covariance eigendecomposition exactly as
# the arrangement arranges.
princomp <- function(x, cor = FALSE, ...) {
    n <- nrow(x)
    nc <- ncol(x)
    ctr <- numeric(nc)
    for (j in 1:nc) {
        acc <- 0
        for (i in 1:n) acc <- acc + x[i, j]
        ctr[j] <- acc / n
    }
    cv <- matrix(0, nc, nc)
    for (a in 1:nc) {
        for (b in 1:nc) {
            acc <- 0
            for (i in 1:n) acc <- acc + (x[i, a] - ctr[a]) * (x[i, b] - ctr[b])
            cv[a, b] <- acc / (n - 1)
        }
    }
    eg <- eigen(cv)
    ## GNU's divisor n for the MLE covariance exactly as arranged
    sdev <- sqrt(pmax(eg$values, 0)) * sqrt((n - 1) / n)
    structure(list(sdev = sdev, loadings = eg$vectors, center = ctr), class = "princomp")
}


