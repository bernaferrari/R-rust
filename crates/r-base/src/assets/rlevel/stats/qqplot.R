# Quantile-quantile plot matching GNU stats::qqplot, including unequal-length
# interpolation and Kolmogorov-Smirnov confidence bands (PR#18570).
qqplot <- function(x, y, plot.it = TRUE,
                   xlab = deparse1(substitute(x)),
                   ylab = deparse1(substitute(y)),
                   ...,
                   conf.level = NULL,
                   conf.args = list(exact = NULL, simulate.p.value = FALSE,
                                    B = 2000, col = NA, border = NULL)) {
    force(xlab)
    force(ylab)
    x <- sx <- sort(x)
    y <- sy <- sort(y)
    lenx <- length(sx)
    leny <- length(sy)
    if (leny < lenx) {
        sx <- approx(1L:lenx, sx, n = leny)$y
    } else if (leny > lenx) {
        sy <- approx(1L:leny, sy, n = lenx)$y
    }
    if (is.null(conf.level)) {
        if (plot.it)
            plot(sx, sy, xlab = xlab, ylab = ylab, ...)
        return(invisible(list(x = sx, y = sy)))
    }
    if (conf.level < 0 || conf.level > 1)
        stop("'conf.level' is not a probability")
    N <- lenx + leny
    exact <- conf.args$exact
    simulate <- if (is.null(conf.args$simulate.p.value)) FALSE else conf.args$simulate.p.value
    B <- if (is.null(conf.args$B)) 2000 else conf.args$B
    col <- if (is.null(conf.args$col)) NA else conf.args$col
    border <- conf.args$border
    if (is.null(exact))
        exact <- lenx * leny < 10000
    z <- c(x, y)
    if (!any(duplicated(z)))
        z <- NULL
    ca <- qsmirnov(conf.level, sizes = c(lenx, leny), z = z,
                   exact = exact && !simulate, simulate = simulate, B = B)
    i <- as.double(seq_along(x))
    Rl <- ceiling(i * N / lenx - ca * as.double(leny)) - i
    Rl[Rl < 1] <- NA
    Rl[Rl > leny] <- NA
    Rr <- floor(i * N / lenx - leny / lenx + ca * as.double(leny)) - i + 1
    Rr[Rr < 1] <- NA
    Rr[Rr > leny] <- NA
    lwr <- y[Rl]
    upr <- y[Rr]
    if (leny < lenx) {
        lwr <- approx(x, lwr, xout = sx)$y
        upr <- approx(x, upr, xout = sx)$y
    }
    ret <- list(x = sx, y = sy, lwr = lwr, upr = upr)
    if (plot.it) {
        plot(sx, sy, xlab = xlab, ylab = ylab, type = "n", ...)
        xp <- c(min(x) - diff(range(x)) / 2, sx, max(x) + diff(range(x)) / 2)
        lp <- c(min(sy) - diff(range(sy)) / 2, lwr, max(sy) + diff(range(sy)) / 2)
        up <- c(min(sy) - diff(range(sy)) / 2, upr, max(sy) + diff(range(sy)) / 2)
        xp <- c(xp, rev(xp))
        yp <- c(lp, rev(up))
        xp <- xp[!is.na(yp)]
        yp <- yp[!is.na(yp)]
        xn <- c(xp[1L], rep(xp[-1L], each = 2))
        yn <- c(rep(yp[-length(yp)], each = 2), yp[length(yp)])
        polygon(x = xn, y = yn, col = col, border = border)
        points(sx, sy, ...)
    }
    invisible(ret)
}


