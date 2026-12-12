ccf <- function(x, y, lag.max = NULL,
                type = c("correlation", "covariance"),
                plot = TRUE, na.action = na.fail, ...)
{
    type <- match.arg(type)
    if(is.matrix(x) || is.matrix(y))
        stop("univariate time series only")
    X <- ts.intersect(as.ts(x), as.ts(y))
    colnames(X) <- c(deparse(substitute(x))[1L], deparse(substitute(y))[1L])
    acf.out <- acf(X, lag.max = lag.max, plot = FALSE, type = type,
                   na.action = na.action)
    lag <- c(rev(acf.out$lag[-1,2,1]), acf.out$lag[,1,2])
    y   <- c(rev(acf.out$acf[-1,2,1]), acf.out$acf[,1,2])
    acf.out$acf <- array(y, dim=c(length(y),1L,1L))
    acf.out$lag <- array(lag, dim=c(length(y),1L,1L))
    acf.out$snames <- paste(acf.out$snames, collapse = " & ")
    if (plot) {
        plot(acf.out, ...)
        return(invisible(acf.out))
    } else return(acf.out)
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
print.acf <- function(x, digits = 3L, ...)
{
    type <- match(x$type, c("correlation", "covariance", "partial"))
    msg <- c("Autocorrelations", "Autocovariances", "Partial autocorrelations")
    cat("\n", msg[type]," of series ", sQuote(x$series), ", by lag\n\n",
        sep = "")
    nser <- ncol(x$lag)
    if(type != 2) x$acf <- round(x$acf, digits)
    if(nser == 1) {
        acfs <- setNames(drop(x$acf), format(drop(x$lag), digits = 3L))
        print(acfs, digits = digits, ...)
    } else {
        acfs <- format(x$acf, ...)
        lags <- format(x$lag, digits = 3L)
        acfs <- array(paste0(acfs, " (", lags, ")"), dim = dim(x$acf))
        dimnames(acfs)  <- list(rep("", nrow(x$lag)), x$snames, x$snames)
        print(acfs, quote = FALSE, ...)
    }
    invisible(x)
}
