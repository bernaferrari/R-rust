# GNU's ar.yw univariate path exactly.
ar <- function(x, aic = TRUE, order.max = NULL, demean = TRUE, ...) {
    xfreq <- frequency(as.ts(x))
    x <- as.numeric(x)
    if (demean) {
        xm <- mean(x)
        x <- x - xm
    } else xm <- 0
    n.used <- length(x)
    n.obs <- length(x)
    if (is.null(order.max)) order.max <- min(n.obs - 1, floor(10 * log10(n.obs)))
    order.max <- floor(order.max)
    r <- .acf_covariance(x, order.max)
    z <- .eureka(order.max, r)
    coefs <- z$coefs
    vars <- z$vars
    var.pred <- c(r[1], vars)
    xaic <- n.obs * log(var.pred) + 2 * (0:order.max) + 2 * demean
    maic <- min(xaic)
    xaic <- xaic - maic
    order <- if (aic) (0:order.max)[xaic == 0] else order.max
    arcoef <- if (order > 0) coefs[order, 1:order] else numeric()
    var.pred <- var.pred[order + 1]
    var.pred <- var.pred * n.obs / (n.obs - (order + 1))
    structure(list(order = order, ar = arcoef, var.pred = var.pred, x.mean = xm,
         aic = xaic, n.used = n.used, n.obs = n.obs, order.max = order.max,
         frequency = xfreq, method = "Yule-Walker", series = "x"), class = "ar")
}

