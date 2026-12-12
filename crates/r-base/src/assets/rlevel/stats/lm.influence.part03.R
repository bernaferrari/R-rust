# GNU's lm.influence exactly — the hat diagonal, the leave-one-out
# residual standard errors and the weighted residuals exactly as the
# influence lattice arranges.
lm.influence <- function(model, do.coef = TRUE) {
    X <- model$x.matrix
    if (is.null(X)) X <- model.matrix(model)
    res <- model$residuals
    n <- length(model$y)
    keep <- !is.na(model$coefficients)
    Xk <- X[, keep, drop = FALSE]
    p <- sum(keep)
    rdf <- model$df.residual
    rss <- sum(res^2)
    xtxinv <- solve(crossprod(Xk))
    hat <- numeric(n)
    for (i in 1:n) {
        xi <- Xk[i, ]
        hat[i] <- sum(xi * as.numeric(xtxinv %*% xi))
    }
    sigma <- numeric(n)
    for (i in 1:n) {
        sigma[i] <- sqrt((rss - res[i]^2 / (1 - hat[i])) / (rdf - 1))
    }
    list(hat = hat, sigma = sigma, wt.res = res)
}
