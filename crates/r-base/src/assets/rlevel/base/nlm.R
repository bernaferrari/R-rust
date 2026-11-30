optimize <- function(f, interval, ..., lower = min(interval), upper = max(interval),
                     maximum = FALSE, tol = .Machine$double.eps^0.25) {
    a <- lower
    b <- upper
    if (!is.finite(a) || !is.finite(b) || a >= b) stop("invalid 'xmin' or 'xmax'")
    if (!is.finite(tol) || tol <= 0) stop("invalid 'tol' value")
    objective <- function(x) {
        y <- f(x, ...)
        if (!is.numeric(y) || length(y) != 1L) stop("invalid function value in 'optimize'")
        if (maximum) y <- -y
        if (is.finite(y)) return(y)
        if (is.na(y)) {
            warning("NA/NaN replaced by maximum positive value")
            return(.Machine$double.xmax)
        }
        if (y < 0) {
            warning("-Inf replaced by maximally negative value")
            return(-.Machine$double.xmax)
        }
        warning("Inf replaced by maximum positive value")
        .Machine$double.xmax
    }
    golden <- (3 - sqrt(5)) / 2
    x <- a + golden * (b - a)
    v <- x
    w <- x
    fx <- objective(x)
    fv <- fx
    fw <- fx
    d <- 0
    e <- 0
    repeat {
        middle <- (a + b) / 2
        step <- sqrt(.Machine$double.eps) * abs(x) + tol / 3
        if (abs(x - middle) <= 2 * step - (b - a) / 2) break
        p <- 0
        q <- 0
        r <- 0
        if (abs(e) > step) {
            r <- (x - w) * (fx - fv)
            q <- (x - v) * (fx - fw)
            p <- (x - v) * q - (x - w) * r
            q <- 2 * (q - r)
            if (q > 0) p <- -p else q <- -q
            r <- e
            e <- d
        }
        if (abs(p) >= abs(q * r / 2) || p <= q * (a-x) || p >= q * (b-x)) {
            e <- if (x < middle) b-x else a-x
            d <- golden * e
        } else {
            d <- p / q
            u <- x + d
            if (u-a < 2*step || b-u < 2*step)
                d <- if (x >= middle) -step else step
        }
        u <- x + (if (abs(d) >= step) d else if (d > 0) step else -step)
        fu <- objective(u)
        if (fu <= fx) {
            if (u < x) b <- x else a <- x
            v <- w
            fv <- fw
            w <- x
            fw <- fx
            x <- u
            fx <- fu
        } else {
            if (u < x) a <- u else b <- u
            if (fu <= fw || w == x) {
                v <- w
                fv <- fw
                w <- u
                fw <- fu
            } else if (fu <= fv || v == x || v == w) {
                v <- u
                fv <- fu
            }
        }
    }
    if (maximum) list(maximum = x, objective = f(x, ...))
    else list(minimum = x, objective = f(x, ...))
}

