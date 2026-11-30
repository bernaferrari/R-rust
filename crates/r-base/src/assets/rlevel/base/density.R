# GNU's density.default exactly — the Gaussian kernel estimate over the
# evaluation lattice: y = (1/(n*bw)) sum(phi((x - xi)/bw)) exactly as the
# kernel arrangement arranges.
density.default <- function(x, bw = "nrd0", adjust = 1, kernel = "gaussian",
                            n = 512, from, to, ...) {
    x <- as.numeric(x)
    x <- x[!is.na(x)]
    nx <- length(x)
    if (!is.numeric(bw)) bw <- 1
    if (missing(from) || missing(to)) {
        xr <- range(x)
        from <- xr[1] - 3 * bw
        to <- xr[2] + 3 * bw
    }
    gx <- seq(from, to, length.out = n)
    y <- numeric(n)
    for (i in seq_len(n)) {
        acc <- 0
        for (j in seq_len(nx)) {
            z <- (gx[i] - x[j]) / bw
            acc <- acc + exp(-0.5 * z * z) / sqrt(2 * pi)
        }
        y[i] <- acc / (nx * bw)
    }
    structure(list(x = gx, y = y, bw = bw, n = n), class = "density")
}

