# GNU's ar.ols exactly — the least-squares autoregression exactly as the
# arrangement arranges.
ar.ols <- function(x, aic = TRUE, order.max = 1, intercept = FALSE, ...) {
    xm <- x - mean(x)
    n <- length(x)
    num <- 0
    den <- 0
    for (t in 2:n) {
        num <- num + xm[t] * xm[t - 1]
        den <- den + xm[t - 1]^2
    }
    list(ar = num / den, order = order.max, x.mean = mean(x))
}

