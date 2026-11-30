# GNU's mahalanobis exactly — the rowwise quadratic form exactly as the
# arrangement arranges.
mahalanobis <- function(x, center, cov, ...) {
    cinv <- solve(cov)
    nr <- nrow(x)
    out <- numeric(nr)
    for (i in 1:nr) {
        dd <- x[i, ] - center
        acc <- 0
        for (a in 1:length(dd)) {
            for (b in 1:length(dd)) {
                acc <- acc + dd[a] * cinv[a, b] * dd[b]
            }
        }
        out[i] <- acc
    }
    out
}

