# GNU's fmm spline coefficients exactly — the tridiagonal arrangement with
# the divided-difference end conditions ported from splines.c.
.spline_coef_fmm <- function(x, y) {
    n <- length(x)
    if (n < 3) {
        t <- y[2] - y[1]
        b1 <- t / (x[2] - x[1])
        return(list(b = c(b1, b1), c = c(0, 0), d = c(0, 0)))
    }
    nm1 <- n - 1
    b <- numeric(n)
    cc <- numeric(n)
    d <- numeric(n)
    d[1] <- x[2] - x[1]
    cc[2] <- (y[2] - y[1]) / d[1]
    for (i in 2:(n - 1)) {
        d[i] <- x[i + 1] - x[i]
        b[i] <- 2 * (d[i - 1] + d[i])
        cc[i + 1] <- (y[i + 1] - y[i]) / d[i]
        cc[i] <- cc[i + 1] - cc[i]
    }
    b[1] <- -d[1]
    b[n] <- -d[nm1]
    cc[1] <- 0
    cc[n] <- 0
    if (n > 3) {
        cc[1] <- cc[3] / (x[4] - x[2]) - cc[2] / (x[3] - x[1])
        cc[n] <- cc[nm1] / (x[n] - x[n - 2]) - cc[n - 2] / (x[nm1] - x[n - 3])
        cc[1] <- cc[1] * d[1]^2 / (x[4] - x[1])
        cc[n] <- -cc[n] * d[nm1]^2 / (x[n] - x[n - 3])
    }
    for (i in 2:n) {
        t <- d[i - 1] / b[i - 1]
        b[i] <- b[i] - t * d[i - 1]
        cc[i] <- cc[i] - t * cc[i - 1]
    }
    cc[n] <- cc[n] / b[n]
    for (i in nm1:1) {
        cc[i] <- (cc[i] - d[i] * cc[i + 1]) / b[i]
    }
    b[n] <- (y[n] - y[n - 1]) / d[n - 1] + d[n - 1] * (cc[n - 1] + 2 * cc[n])
    for (i in 1:nm1) {
        b[i] <- (y[i + 1] - y[i]) / d[i] - d[i] * (cc[i + 1] + 2 * cc[i])
        d[i] <- (cc[i + 1] - cc[i]) / d[i]
        cc[i] <- 3 * cc[i]
    }
    cc[n] <- 3 * cc[n]
    d[n] <- d[nm1]
    list(b = b, c = cc, d = d)
}
# GNU's splinefun exactly — the piecewise cubic evaluation closure in the
# Horner arrangement.
splinefun <- function(x, y = NULL, method = "fmm") {
    if (is.null(y)) {
        y <- x$y
        x <- x$x
    }
    n <- length(x)
    coefs <- .spline_coef_fmm(x, y)
    b <- coefs$b
    cc <- coefs$c
    d <- coefs$d
    force(x)
    force(y)
    function(v) {
        out <- numeric(length(v))
        for (k in seq_along(v)) {
            u <- v[k]
            if (u <= x[1]) {
                i <- 1
            } else if (u >= x[n]) {
                i <- n - 1
            } else {
                i <- max(which(x <= u))
                if (i >= n) i <- n - 1
            }
            dx <- u - x[i]
            out[k] <- y[i] + dx * (b[i] + dx * (cc[i] + dx * d[i]))
        }
        out
    }
}
