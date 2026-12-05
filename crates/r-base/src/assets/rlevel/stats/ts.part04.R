# GNU's arima.sim exactly — the filter-convolution simulation with the
# burn-in discard and the integration inversion.
arima.sim <- function(model, n, rand.gen = rnorm, innov = rand.gen(n),
                      n.start = NA, start.innov = rand.gen(n.start)) {
    if (!is.list(model)) stop("'model' must be list")
    if (n <= 0L) stop("'n' must be strictly positive")
    p <- length(model$ar)
    if (p) {
        minroots <- min(Mod(polyroot(c(1, -model$ar))))
        if (minroots <= 1) stop("'ar' part of model is not stationary")
    }
    q <- length(model$ma)
    if (is.na(n.start)) {
        n.start <- p + q + if (p > 0) ceiling(6 / log(minroots)) else 0
    }
    d <- 0
    if (!is.null(model$order)) {
        ord <- model$order
        d <- ord[2L]
    }
    x <- ts(c(start.innov[seq_len(n.start)], innov[1L:n]), start = 1 - n.start)
    if (length(model$ma)) {
        x <- filter(x, c(1, model$ma), sides = 1L)
        x[seq_along(model$ma)] <- 0
    }
    if (length(model$ar)) x <- filter(x, model$ar, method = "recursive")
    if (n.start > 0) x <- x[-(seq_len(n.start))]
    if (d > 0) x <- diffinv(x, differences = d)
    as.ts(x)
}


