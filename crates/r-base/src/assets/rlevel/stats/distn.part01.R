# GNU's qtukey exactly — bisection inversion of the ptukey arrangement
# exactly as the quantile lattice arranges.
qtukey <- function(p, nmeans, df, ...) {
    lo <- 0
    hi <- 1
    while (ptukey(hi, nmeans, df) < p && hi < 1e6) hi <- hi * 2
    for (iter in 1:200) {
        mid <- (lo + hi) / 2
        if (ptukey(mid, nmeans, df) < p) {
            lo <- mid
        } else {
            hi <- mid
        }
    }
    (lo + hi) / 2
}


