# GNU's covratio exactly — the leave-one-out covariance ratio over the
# hat-matrix diagonal and the deleted residual variance.
covratio <- function(model, ...) {
    X <- model$x.matrix
    # GNU's complete-case lattice exactly — the influence measures read the
    # fitted design without the omitted rows exactly as the na.exclude
    # lattice arranges, the result padding back through naresid exactly.
    if (!is.null(model$na.action) && length(model$na.action)) {
        X <- X[-model$na.action, , drop = FALSE]
    }
    n <- nrow(X)
    p <- model$rank
    XtXi <- solve(crossprod(X))
    H <- X %*% XtXi %*% t(X)
    h <- diag(H)
    r <- model$residuals
    sse <- sum(r^2)
    s2 <- sse / (n - p)
    out <- numeric(n)
    for (i in 1:n) {
        s2i <- ((n - p) * s2 - r[i]^2 / (1 - h[i])) / (n - p - 1)
        out[i] <- (s2i / s2)^p / (1 - h[i])
    }
    names(out) <- names(model$residuals)
    .naresid.pad(model$na.action, out)
}


