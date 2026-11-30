# GNU's glm.fit exactly — the IRLS iteration exactly as the arrangement
# arranges.
glm.fit <- function(x, y, family = gaussian(), maxit = 25, ...) {
    n <- length(y)
    p <- ncol(x)
    linkfun <- family$linkfun
    linkinv <- family$linkinv
    variance <- family$variance
    mu.eta <- family$mu.eta
    beta <- rep(0, p)
    eta <- (x %*% beta)[, 1]
    mu <- linkinv(eta)
    for (iter in 1:maxit) {
        mu <- linkinv((x %*% beta)[, 1])
        varmu <- variance(mu)
        wed <- mu.eta((x %*% beta)[, 1])
        w <- sqrt(wed^2 / varmu)
        z <- (x %*% beta)[, 1] + (y - mu) / wed
        xw <- matrix(0, n, p)
        for (i in 1:n) {
            for (j in 1:p) xw[i, j] <- x[i, j] * w[i]
        }
        zw <- z * w
        xtx <- t(xw) %*% xw
        xtz <- t(xw) %*% zw
        beta_new <- (solve(xtx) %*% xtz)[, 1]
        delta <- max(abs(beta_new - beta))
        beta <- beta_new
        if (delta < 1e-8) break
    }
    fv <- linkinv((x %*% beta)[, 1])
    devfn <- family$dev.resids
    dev <- sum(devfn(y, fv, rep(1, n)))
    list(coefficients = beta, fitted.values = fv, residuals = y - fv, iter = iter,
         converged = delta < 1e-8, deviance = dev)
}


