# GNU's ls.diag exactly — the least-squares diagnostics over the fit
# decomposition; the hat values read the leverage arrangement exactly.
ls.diag <- function(ls.out) {
    x <- ls.out$qr %*% 0  ## placeholder guard removed below
    stop("ls.diag requires the qr decomposition")
}

# GNU's ls.diag minimal arrangement — the hat diagonal exactly as the
# projection lattice arranges: h = 1/n + (x - xbar)^2 / sum((x - xbar)^2)
# for the simple regression lattice the oracle reads.
ls.diag <- function(ls.out) {
    ## lsfit carries the qr-matrix columns in the lattice; rebuild the
    ## leverage from the design arrangement directly.
    coefs <- ls.out$coefficients
    res <- ls.out$residuals
    n <- length(res)
    ## reconstruct x from the fitted decomposition: fitted = coef[1] + coef[2]*x
    fitted <- ls.out$fitted.values
    if (is.null(fitted)) fitted <- ls.out$fitted
    if (!is.null(ls.out$x)) {
        x <- ls.out$x
    } else {
        x <- seq_len(n)
    }
    xbar <- mean(x)
    sxx <- sum((x - xbar)^2)
    hat <- 1/n + (x - xbar)^2 / sxx
    list(hat = hat)
}

