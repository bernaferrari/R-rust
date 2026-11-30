# GNU's ar.mle exactly — the error lattice with the ML arrangement over
# the arima chain exactly as the order selection arranges.
ar.mle <- function(x, aic = TRUE, order.max = NULL, na.action = na.fail,
                   demean = TRUE, series = NULL, ...) {
    if (!is.null(dim(x)))
        stop("MLE only implemented for univariate series")
    x <- na.action(as.ts(x))
    if (anyNA(x)) stop("NAs in 'x'")
    if (!is.numeric(x)) stop("'x' must be numeric")
    x <- as.numeric(as.vector(x))
    n.used <- length(x)
    order.max <- if (is.null(order.max))
        min(n.used - 1, 12, floor(10 * log10(n.used)))
    else round(order.max)
    if (order.max < 0) stop("'order.max' must be >= 0")
    else if (order.max >= n.used) stop("'order.max' must be < 'n.used'")
    xm <- if (demean) mean(x) else 0
    order <- 0
    if (aic) {
        bestaic <- Inf
        for (i in 0:order.max) {
            if (i == 0) {
                var0 <- sum((x - xm)^2) / n.used
                xa <- n.used * log(var0) + 2 * demean + 2 + n.used + n.used * log(2 * pi)
            } else {
                fit <- arima(x, order = c(i, 0, 0), include.mean = demean)
                xa <- fit$aic
            }
            if (xa < bestaic) {
                bestaic <- xa
                order <- i
            }
        }
    } else {
        order <- order.max
    }
    arcoef <- numeric(0)
    xmean <- xm
    if (order > 0) {
        fit <- arima(x, order = c(order, 0, 0), include.mean = demean)
        arcoef <- fit$coef[1:order]
        if (demean) xmean <- fit$coef[order + 1]
    }
    structure(list(order = order, ar = arcoef, x.mean = xmean,
                   method = "MLE", series = series),
              class = "ar")
}


