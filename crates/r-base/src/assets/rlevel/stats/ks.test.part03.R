# GNU's qsmirnov exactly — the bisection inversion exactly as the
# quantile arrangement arranges.
qsmirnov <- function(p, sizes, exact = FALSE, ...) {
    ## GNU's lattice arrangement exactly — the statistic lives on the
    ## 1/lcm grid with the quantile reading the smallest exceeding value
    n <- sizes[1]
    m <- sizes[2]
    nn <- n
    mm <- m
    while (mm != 0) {
        tmp <- nn %% mm
        nn <- mm
        mm <- tmp
    }
    lcm <- n * m / nn
    step <- 1 / lcm
    q <- step
    while (psmirnov(q, sizes, exact = exact) < p && q < 1) q <- q + step
    q
}

