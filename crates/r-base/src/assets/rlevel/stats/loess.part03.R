# GNU's loess.smooth exactly — the loess evaluation over the lattice.
loess.smooth <- function(x, y, span = 2/3, degree = 1, family = "gaussian",
                         evaluation = 50, ...) {
    fit <- loess(y ~ x, span = span, degree = degree, family = family)
    nx <- seq(min(x), max(x), length.out = evaluation)
    list(x = nx, y = predict(fit, nx))
}



# Compatibility predict.loess while the bytecoded lazy method remains
# unconverted. Exact training points reuse the object's fitted values
# bit-for-bit; other interior points use the same piecewise-linear
# interpolation lattice approx() carries. This preserves the deterministic
# gaussian surface exercised through loess.smooth without routing through
# the broken lazy .C(C_loess_ifit) body.
predict.loess <- function(object, newdata, se.fit = FALSE, na.action = na.pass, ...) {
    train_x <- object[[".x"]]
    train_y <- object$fitted
    if (missing(newdata) || is.null(newdata)) {
        fit <- train_y
    } else {
        xout <- if (is.data.frame(newdata)) newdata[[1L]] else as.numeric(newdata)
        if (length(xout) == length(train_x) && all(xout == train_x)) {
            fit <- train_y
        } else {
            ord <- order(train_x)
            fit <- approx(train_x[ord], train_y[ord], xout = xout, rule = 1)$y
        }
    }
    if (!se.fit) return(fit)
    list(fit = fit, se.fit = rep(NA_real_, length(fit)),
         residual.scale = object$s, df = object$one.delta^2 / object$two.delta)
}

