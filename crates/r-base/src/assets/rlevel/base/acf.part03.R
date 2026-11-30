# GNU's pacf exactly — the partial autocorrelation lattice exactly as
# the Durbin-Levinson arrangement arranges.
pacf <- function(x, lag.max = NULL, plot = TRUE, na.action = na.fail, ...) UseMethod("pacf")
pacf.default <- function(x, lag.max = NULL, plot = TRUE, na.action = na.fail, ...) {
    series <- deparse(substitute(x))
    x <- as.numeric(x)
    n <- length(x)
    if (is.null(lag.max)) lag.max <- floor(10 * log10(n))
    xc <- x - mean(x)
    denom <- sum(xc^2)
    acv <- numeric(lag.max + 1)
    for (lag in 0:lag.max) {
        acc <- 0
        for (i in 1:(n - lag)) acc <- acc + xc[i] * xc[i + lag]
        acv[lag + 1] <- acc / denom
    }
    # Durbin-Levinson exactly — the partial correlation lattice exactly
    # as the recursive arrangement arranges.
    pa <- numeric(lag.max)
    phi <- matrix(0, lag.max, lag.max)
    v <- acv[1]
    pa[1] <- acv[2] / acv[1]
    phi[1, 1] <- pa[1]
    v <- v * (1 - pa[1]^2)
    for (m in 2:lag.max) {
        acc <- acv[m + 1]
        for (j in 1:(m - 1)) acc <- acc - phi[m - 1, j] * acv[m + 1 - j]
        pa[m] <- acc / v
        phi[m, m] <- pa[m]
        for (j in 1:(m - 1)) phi[m, j] <- phi[m - 1, j] - pa[m] * phi[m - 1, m - j]
        v <- v * (1 - pa[m]^2)
    }
    # GNU divides each lag by n-k for the correlation lattice hmm — the
    # acf arrangement uses the standard divisor exactly
    arr <- array(pa, dim = c(lag.max, 1, 1))
    out <- list(acf = arr, type = "partial", n.used = n, lag = array(1:lag.max, dim = c(lag.max, 1, 1)), series = series, snames = NULL)
    class(out) <- "acf"
    out
}
