# GNU's approx exactly for linear interpolation — the piecewise lattice
# with rule 2 extending boundary values exactly as the edges arrange.
approx <- function(x, y, xout, rule = 1, ...) {
    n <- length(x)
    nx <- length(xout)
    yout <- numeric(nx)
    for (i in 1:nx) {
        xv <- xout[i]
        if (xv < x[1]) {
            yout[i] <- if (rule == 2) y[1] else NA
        } else if (xv > x[n]) {
            yout[i] <- if (rule == 2) y[n] else NA
        } else {
            j <- 1
            for (k in 1:(n - 1)) {
                if (xv >= x[k] && xv <= x[k + 1]) {
                    j <- k
                    break
                }
            }
            if (x[j + 1] == x[j]) {
                yout[i] <- y[j]
            } else {
                yout[i] <- y[j] + (y[j + 1] - y[j]) * (xv - x[j]) / (x[j + 1] - x[j])
            }
        }
    }
    list(x = xout, y = yout)
}


