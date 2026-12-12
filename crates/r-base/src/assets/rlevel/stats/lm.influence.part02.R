# GNU's covratio exactly — the leave-one-out covariance ratio over the
# hat-matrix diagonal and the deleted residual variance.
covratio <- function(model, ...) {
    X <- model$x.matrix
    if (is.null(X)) X <- model.matrix(model)
    r <- model$residuals
    # Older fitted objects stored the design before row omission.
    if (nrow(X) > length(r) && length(model$na.action))
        X <- X[-model$na.action, , drop = FALSE]
    keep <- !is.na(model$coefficients)
    X <- X[, keep, drop = FALSE]
    if (!is.null(model$weights)) {
        w <- sqrt(model$weights)
        X <- X * w
        r <- r * w
    }
    n <- nrow(X)
    p <- model$rank
    XtXi <- solve(crossprod(X))
    H <- X %*% XtXi %*% t(X)
    h <- diag(H)
    sse <- sum(r^2)
    s2 <- sse / (n - p)
    out <- numeric(n)
    for (i in 1:n) {
        s2i <- ((n - p) * s2 - r[i]^2 / (1 - h[i])) / (n - p - 1)
        out[i] <- (s2i / s2)^p / (1 - h[i])
    }
    names(out) <- names(model$residuals)
    naresid(model$na.action, out)
}


