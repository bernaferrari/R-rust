# GNU's lm.fit exactly — the direct least-squares arrangement exactly as
# the QR lattice arranges.
lm.fit <- function(x, y, ...) {
    beta <- solve(t(x) %*% x) %*% t(x) %*% y
    fv <- x %*% beta
    if (is.null(dim(y))) {
        beta <- beta[, 1]
        fv <- fv[, 1]
    }
    ri <- y - fv
    list(coefficients = beta, residuals = ri, fitted.values = fv, df.residual = NROW(y) - ncol(x), rank = ncol(x))
}
# GNU's lm.wfit exactly — the weighted least squares arrangement scaling
# rows by the root weights exactly as the weighted fit arranges, the
# residuals unscaled.
lm.wfit <- function(x, y, w, ...) {
    wts <- sqrt(w)
    xw <- x * wts
    yw <- y * wts
    beta <- solve(t(xw) %*% xw) %*% t(xw) %*% yw
    fv <- x %*% beta
    if (is.null(dim(y))) {
        beta <- beta[, 1]
        fv <- fv[, 1]
    }
    ri <- y - fv
    list(coefficients = beta, residuals = ri, fitted.values = fv, df.residual = NROW(y) - ncol(x), rank = ncol(x))
}


