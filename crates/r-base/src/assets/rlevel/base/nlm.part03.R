# GNU's uniroot exactly — the Brent arrangement bracketing the root
# exactly as the safeguarded interpolation arranges.
uniroot <- function(f, interval, ..., tol = .Machine$double.eps^0.25, maxiter = 1000) {
    lower <- interval[1]
    upper <- interval[2]
    fenv <- environment(f)
    fa <- f(lower, ...)
    fb <- f(upper, ...)
    if (fa * fb > 0) stop("f() values at end points not of opposite sign")
    a <- lower
    b <- upper
    c <- a
    fc <- fa
    d <- b - a
    e <- d
    for (iter in 1:maxiter) {
        if (fb * fc > 0) {
            c <- a
            fc <- fa
            d <- b - a
            e <- d
        }
        if (abs(fc) < abs(fb)) {
            a <- b
            b <- c
            c <- a
            fa <- fb
            fb <- fc
            fc <- fa
        }
        tol1 <- 2 * .Machine$double.eps * abs(b) + tol / 2
        xm <- (c - b) / 2
        if (abs(xm) <= tol1 || fb == 0) {
            return(list(root = b, f.root = fb, iter = iter, estim.prec = abs(xm)))
        }
        if (abs(e) >= tol1 && abs(fa) > abs(fb)) {
            s <- fb / fa
            if (a == c) {
                p <- 2 * xm * s
                q <- 1 - s
            } else {
                q <- fa / fc
                r <- fb / fc
                p <- s * (2 * xm * q * (q - r) - (b - a) * (r - 1))
                q <- (q - 1) * (r - 1) * (s - 1)
            }
            if (p > 0) q <- -q
            p <- abs(p)
            if (2 * p < min(3 * xm * q - abs(tol1 * q), abs(e * q))) {
                e <- d
                d <- p / q
            } else {
                d <- xm
                e <- d
            }
        } else {
            d <- xm
            e <- d
        }
        a <- b
        fa <- fb
        if (abs(d) > tol1) {
            b <- b + d
        } else {
            b <- b + if (xm > 0) tol1 else -tol1
        }
        fb <- f(b, ...)
    }
    list(root = b, f.root = fb, iter = maxiter, estim.prec = abs(xm))
}
