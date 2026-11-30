# GNU's Kalman.R wrappers exactly — the filter arrangement over the
# generic recursion with the values/resid/states shape.
KalmanLike <- function(y, mod, nit = 0L, update = FALSE) {
    x <- .kalman_like(y, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V,
                      mod$h, as.numeric(mod$Pn), nit)
    vals <- x[[1]]
    list(Lik = 0.5 * (log(vals[1]) + vals[2]), s2 = vals[1])
}

KalmanRun <- function(y, mod, nit = 0L, update = FALSE) {
    x <- .kalman_like(y, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V,
                      mod$h, as.numeric(mod$Pn), nit)
    vals <- x[[1]]
    n <- length(y)
    pp <- length(mod$a)
    st <- x[[3]]
    states <- matrix(st, n, pp)
    list(values = c(Lik = 0.5 * (log(vals[1]) + vals[2]), s2 = vals[1]),
         resid = x[[2]], states = states)
}

KalmanForecast <- function(n.ahead = 10L, mod, update = FALSE) {
    x <- .kalman_fore(n.ahead, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V, mod$h)
    list(pred = x[[1]], var = x[[2]])
}


# GNU's KalmanSmooth wrapper exactly — the smoother with the variance
# reshaped into the n×p×p arrangement.
KalmanSmooth <- function(y, mod, nit = 0L) {
    z <- .kalman_smooth(y, mod$Z, mod$a, as.numeric(mod$P), mod$T, mod$V,
                        mod$h, as.numeric(mod$Pn), nit)
    n <- length(y)
    pp <- length(mod$a)
    smooth <- matrix(z[[1]], n, pp)
    varr <- z[[2]]
    dim(varr) <- c(n, pp, pp)
    list(smooth = smooth, var = varr)
}


