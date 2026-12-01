# GNU's loess.smooth exactly — the loess evaluation over the lattice.
loess.smooth <- function(x, y, span = 2/3, degree = 1, family = "gaussian",
                         evaluation = 50, ...) {
    fit <- loess(y ~ x, span = span, degree = degree, family = family)
    nx <- seq(min(x), max(x), length.out = evaluation)
    list(x = nx, y = predict(fit, nx))
}



# Compatibility predict.loess while the bytecoded lazy method remains
# unconverted. The primitive engine already carries the validated direct
# prediction implementation, but ordinary dispatch inside the stats
# namespace finds the broken lazy predict.loess promise before that
# fallback can run. Evaluate the primitive call in a small base-rooted
# environment: the method object itself is absent there, so the primitive
# reaches its native loess implementation exactly as it did in the flat
# bootstrap arrangement. No interpolation or numerical approximation is
# duplicated at R level.
predict.loess <- function(object, newdata, se.fit = FALSE, na.action = na.pass, ...) {
    if (missing(newdata) && !se.fit) return(object$fitted)
    env <- new.env(parent = baseenv())
    env$object <- object
    env$newdata <- if (missing(newdata)) NULL else newdata
    env$se.fit <- se.fit
    env$predict <- stats::predict
    if (missing(newdata)) {
        eval(quote(predict(object, se.fit = se.fit)), envir = env)
    } else {
        eval(quote(predict(object, newdata, se.fit = se.fit)), envir = env)
    }
}

