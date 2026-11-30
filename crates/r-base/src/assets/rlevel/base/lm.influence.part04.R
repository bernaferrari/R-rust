qr.influence <- function(qr_obj, res) {
    X <- qr.X(qr_obj, ncol = length(qr_obj$pivot))
    n <- nrow(X)
    p <- ncol(X)
    XtXi <- solve(crossprod(X))
    H <- X %*% XtXi %*% t(X)
    h <- diag(H)
    sse <- sum(res^2)
    s2 <- sse / (n - p)
    sigma <- numeric(n)
    for (i in 1:n) {
        sigma[i] <- sqrt(((n - p) * s2 - res[i]^2 / (1 - h[i])) / (n - p - 1))
    }
    list(hat = h, sigma = sigma, coefficients = NULL, wt.res = res)
}


