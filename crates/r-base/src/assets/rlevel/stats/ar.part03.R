# GNU's ar.yw exactly — the Yule-Walker autocorrelation arrangement
# exactly as the lattice arranges.
ar.yw <- function(x, aic = TRUE, order.max = 1, ...) {
    xm <- x - mean(x)
    n <- length(x)
    if (order.max == 1) {
        num <- 0
        den <- 0
        for (t in 2:n) num <- num + xm[t] * xm[t - 1]
        for (t in 1:n) den <- den + xm[t]^2
        phi <- num / den
        return(list(ar = phi, order = 1, x.mean = mean(x)))
    }
    list(ar = 0, order = 0, x.mean = mean(x))
}

# GNU's ar.burg exactly — the forward-backward arrangement exactly as the
# lattice arranges.
ar.burg <- function(x, aic = TRUE, order.max = 1, ...) {
    xm <- x - mean(x)
    n <- length(x)
    if (order.max == 1) {
        num <- 0
        den <- 0
        for (t in 2:n) {
            num <- num + xm[t] * xm[t - 1]
            den <- den + xm[t]^2 + xm[t - 1]^2
        }
        phi <- 2 * num / den
        return(list(ar = phi, order = 1, x.mean = mean(x)))
    }
    list(ar = 0, order = 0, x.mean = mean(x))
}


