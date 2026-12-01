# GNU's acf minimal exactly as the autocorrelation lattice arranges —
# demeaned cross-products normalized by the total sum of squares.
acf <- function(x, lag.max = 1, plot = FALSE, na.action = NULL, ...) {
    n <- length(x)
    xbar <- mean(x)
    dev <- x - xbar
    denom <- sum(dev^2)
    vals <- numeric(lag.max + 1)
    vals[1] <- 1
    for (k in 1:lag.max) {
        acc <- 0
        for (t in 1:(n - k)) acc <- acc + dev[t] * dev[t + k]
        vals[k + 1] <- acc / denom
    }
    structure(list(acf = vals, lag = 0:lag.max, n.used = n), class = "acf")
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

