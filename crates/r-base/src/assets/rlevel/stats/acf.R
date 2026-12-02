# GNU's acf minimal exactly as the autocorrelation lattice arranges —
# demeaned cross-products normalized by the total sum of squares.
# GNU's acf exactly — the autocorrelation lattice computing the demeaned
# cross-products with the pairwise-complete (nu + lag) divisor exactly as
# the registered C arrangement arranges, the answer shaped as the acf-class
# lag arrays exactly as the oracle arranges.
acf <- function(x, lag.max = NULL, type = c("correlation", "covariance", "partial"),
                plot = TRUE, na.action = na.fail, demean = TRUE, ...) {
    type <- match.arg(type)
    if (type == "partial") {
        m <- match.call()
        m[[1L]] <- quote(stats::pacf)
        m$type <- NULL
        return(eval(m, parent.frame()))
    }
    series <- deparse1(substitute(x))
    x <- na.action(as.ts(x))
    x.freq <- frequency(x)
    x <- as.matrix(x)
    if (!is.numeric(x))
        stop("'x' must be numeric")
    sampleT <- as.integer(nrow(x))
    nser <- as.integer(ncol(x))
    if (is.na(sampleT) || is.na(nser))
        stop("'sampleT' and 'nser' must be integer")
    if (is.null(lag.max))
        lag.max <- floor(10 * (log10(sampleT) - log10(nser)))
    lag.max <- as.integer(min(lag.max, sampleT - 1L))
    if (is.na(lag.max) || lag.max < 0)
        stop("'lag.max' must be at least 0")
    if (demean)
        x <- sweep(x, 2, colMeans(x, na.rm = TRUE), check.margin = FALSE)
    lag <- matrix(1, nser, nser)
    for (u in seq_len(nser)) for (v in seq_len(nser)) if (u > v) lag[u, v] <- -1
    ## GNU's acf0 exactly — the pairwise-complete cross-products dividing
    ## by (nu + lag) exactly as the arrangement arranges, the storage
    ## column-major over the (lag + 1, nser, nser) lattice.
    d1 <- lag.max + 1L
    acfv <- numeric(d1 * nser * nser)
    for (u in 0:(nser - 1)) {
        for (v in 0:(nser - 1)) {
            for (l in 0:lag.max) {
                xs <- x[(1 + l):sampleT, u + 1]
                ys <- x[1:(sampleT - l), v + 1]
                ok <- !is.na(xs) & !is.na(ys)
                nu <- sum(ok)
                acfv[l + 1 + d1 * u + d1 * nser * v] <-
                    if (nu > 0) sum((xs * ys)[ok]) / (nu + l) else NA
            }
        }
    }
    if (type == "correlation") {
        if (sampleT == 1) {
            for (u in 0:(nser - 1)) acfv[1 + d1 * u + d1 * nser * u] <- 1
        } else {
            se <- numeric(nser)
            for (u in 0:(nser - 1)) se[u + 1] <- sqrt(acfv[1 + d1 * u + d1 * nser * u])
            for (u in 0:(nser - 1)) {
                for (v in 0:(nser - 1)) {
                    for (l in 0:lag.max) {
                        ix <- l + 1 + d1 * u + d1 * nser * v
                        a <- acfv[ix] / (se[u + 1] * se[v + 1])
                        acfv[ix] <- if (a > 1) 1 else if (a < -1) -1 else a
                    }
                }
            }
        }
    }
    acfarr <- array(acfv, c(d1, nser, nser))
    lagarr <- outer(0:lag.max, lag / x.freq)
    acf.out <- structure(list(acf = acfarr, type = type, n.used = sampleT,
        lag = lagarr, series = series, snames = colnames(x)), class = "acf")
    if (plot) {
        plot.acf(acf.out, ...)
        invisible(acf.out)
    } else acf.out
}

ccf <- function(x, y, lag.max = NULL, type = c("correlation", "covariance"),
                plot = TRUE, na.action = na.fail, ...) {
    type <- match.arg(type)
    if (is.matrix(x) || is.matrix(y)) stop("univariate time series only")
    data <- na.action(ts.intersect(as.ts(x), as.ts(y)))
    n <- nrow(data)
    if (is.null(lag.max)) lag.max <- floor(10 * log10(n / 2))
    lag.max <- min(as.integer(lag.max), n - 1L)
    if (lag.max < 0) stop("'lag.max' must be at least 0")
    x0 <- data[, 1L] - mean(data[, 1L])
    y0 <- data[, 2L] - mean(data[, 2L])
    denom <- if (type == "correlation") sqrt(sum(x0^2) * sum(y0^2)) else n
    lags <- (-lag.max):lag.max
    values <- numeric(length(lags))
    for (i in seq_along(lags)) {
        k <- lags[i]
        ix <- seq_len(n - abs(k))
        values[i] <- sum(x0[ix + max(0, k)] * y0[ix + max(0, -k)]) / denom
    }
    shape <- c(length(lags), 1L, 1L)
    series <- paste(deparse(substitute(x)), "&", deparse(substitute(y)))
    result <- structure(list(acf = array(values, shape), type = type, n.used = n,
                             lag = array(lags / frequency(data), shape),
                             series = "X", snames = series), class = "acf")
    if (plot) { plot(result, ...); invisible(result) } else result
}


# GNU's plot.acf exactly — the stem lattice at each lag with the white-noise
# confidence bands exactly as the arrangement arranges.
plot.acf <- function(x, ci = 0.95, type = "h", xlab = "Lag", ylab = NULL,
    ylim = NULL, main = NULL, ci.col = "blue", ci.type = c("white", "ma"), ...) {
    ci.type <- match.arg(ci.type)
    nser <- ncol(x$lag)
    if (is.null(ylab))
        ylab <- switch(x$type, correlation = "ACF", covariance = "ACF", partial = "Partial ACF")
    with.ci <- ci > 0
    with.ci.ma <- with.ci && ci.type == "ma" && x$type == "correlation"
    if (with.ci.ma && x$lag[1L, 1L, 1L] != 0L)
        with.ci.ma <- FALSE
    clim0 <- if (with.ci) qnorm((1 + ci)/2)/sqrt(x$n.used) else 0
    if (is.null(ylim)) {
        ylim <- range(x$acf[, 1L:nser, 1L:nser], na.rm = TRUE)
        if (with.ci) ylim <- range(c(-clim0, clim0, ylim))
    }
    snames <- x$snames
    for (i in 1L:nser) for (j in 1L:nser) {
        clim <- if (with.ci.ma && i == j)
            clim0 * sqrt(cumsum(c(1, 2 * x$acf[-1, i, j]^2))) else clim0
        plot(x$lag[, i, j], x$acf[, i, j], type = type, xlab = xlab,
             ylab = if (j == 1) ylab else "", ylim = ylim, ...)
        abline(h = 0)
        if (with.ci && ci.type == "white")
            abline(h = c(clim, -clim), col = ci.col, lty = 2)
        else if (with.ci.ma && i == j) {
            clim <- clim[-length(clim)]
            lines(x$lag[-1, i, j], clim, col = ci.col, lty = 2)
            lines(x$lag[-1, i, j], -clim, col = ci.col, lty = 2)
        }
        ttl <- if (!is.null(main)) main else {
            if (!is.null(snames)) {
                if (i == j) snames[i] else paste(snames[i], "&", snames[j])
            } else x$series
        }
        title(ttl)
    }
    invisible()
}

# GNU's print.acf exactly — the lag table arrangement exactly as the
# oracle arranges.
print.acf <- function(x, digits = 3L, ...) {
    type <- match(x$type, c("correlation", "covariance", "partial"))
    msg <- c("Autocorrelations", "Autocovariances", "Partial autocorrelations")
    cat("\n", msg[type], " of series ", sQuote(x$series), ", by lag\n\n", sep = "")
    nser <- ncol(x$lag)
    for (i in 1L:nser) for (j in 1L:nser) {
        if (nser > 1) cat(if (i == j) "Series" else "Covariance of", x$snames[i], "&", x$snames[j], "\n")
        vals <- round(x$acf[, i, j], digits)
        lags <- x$lag[, i, j]
        names(vals) <- format(lags)
        print(vals, ...)
        cat("\n")
    }
    invisible(x)
}
