# GNU's medpolish exactly — the iterative median polish arrangement
# transliterated exactly as the lattice arranges.
medpolish <- function(x, eps = 0.01, maxiter = 10, trace.iter = TRUE, na.rm = FALSE) {
    z <- as.matrix(x)
    nr <- nrow(z)
    nc <- ncol(z)
    t <- 0
    r <- rep(0, nr)
    ce <- rep(0, nc)
    oldsum <- 0
    converged <- FALSE
    for (iter in 1:maxiter) {
        rdelta <- apply(z, 1, median)
        for (i in 1:nr) {
            for (j in 1:nc) z[i, j] <- z[i, j] - rdelta[i]
        }
        r <- r + rdelta
        delta <- median(ce)
        ce <- ce - delta
        t <- t + delta
        cdelta <- apply(z, 2, median)
        for (i in 1:nr) {
            for (j in 1:nc) z[i, j] <- z[i, j] - cdelta[j]
        }
        ce <- ce + cdelta
        delta <- median(r)
        r <- r - delta
        t <- t + delta
        newsum <- sum(abs(z))
        converged <- newsum == 0 || abs(newsum - oldsum) < eps * newsum
        if (converged) break
        oldsum <- newsum
    }
    ans <- list(overall = t, row = r, col = ce, residuals = z)
    class(ans) <- "medpolish"
    ans
}


