# GNU's eureka exactly — the Levinson-Durbin recursion over the
# autocovariance lattice producing per-order coefficients and prediction
# variances.
.eureka <- function(order.max, r) {
    coefs <- matrix(0, order.max, order.max)
    vars <- numeric(order.max)
    coefs[1, 1] <- r[2] / r[1]
    vars[1] <- r[1] * (1 - coefs[1, 1]^2)
    if (order.max >= 2) {
        for (m in 2:order.max) {
            am <- r[m + 1]
            for (j in 1:(m - 1)) am <- am - coefs[m - 1, j] * r[m + 1 - j]
            am <- am / vars[m - 1]
            coefs[m, m] <- am
            for (j in 1:(m - 1)) coefs[m, j] <- coefs[m - 1, j] - am * coefs[m - 1, m - j]
            vars[m] <- vars[m - 1] * (1 - am^2)
        }
    }
    list(coefs = coefs, vars = vars)
}

# GNU's acf covariance arrangement — the divisor stays n at every lag
# exactly as the correlation scaling arranges.
.acf_covariance <- function(x, lag.max) {
    x <- x - mean(x)
    n <- length(x)
    out <- numeric(lag.max + 1)
    for (lag in 0:lag.max) {
        acc <- 0
        for (t in 1:(n - lag)) acc <- acc + x[t] * x[t + lag]
        out[lag + 1] <- acc / n
    }
    out
}

