# GNU's approxfun exactly — the linear interpolation closure over the
# knots, constant extrapolation arrangement via the end values.
approxfun <- function(x, y = NULL, method = "linear", yleft = NULL, yright = NULL, rule = 1) {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    force(x)
    force(y)
    n <- length(x)
    if (is.null(yleft)) yleft <- if (rule == 1) y[1] else NA_real_
    if (is.null(yright)) yright <- if (rule == 1) y[n] else NA_real_
    function(v) {
        out <- numeric(length(v))
        for (i in seq_along(v)) {
            vi <- v[i]
            if (vi < x[1]) {
                out[i] <- if (rule == 2) y[1] else yleft
            } else if (vi > x[n]) {
                out[i] <- if (rule == 2) y[n] else yright
            } else {
                j <- max(which(x <= vi))
                if (j >= n) {
                    out[i] <- y[n]
                } else if (x[j] == vi) {
                    out[i] <- y[j]
                } else {
                    t <- (vi - x[j]) / (x[j + 1] - x[j])
                    out[i] <- y[j] + t * (y[j + 1] - y[j])
                }
            }
        }
        out
    }
}
# GNU's approx exactly — the interpolation evaluated at xout points.
approx <- function(x, y = NULL, xout, method = "linear", n = 50, rule = 1) {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    if (missing(xout)) xout <- seq(min(x), max(x), length.out = n)
    f <- approxfun(x, y, method = method, rule = rule)
    list(x = xout, y = f(xout))
}
