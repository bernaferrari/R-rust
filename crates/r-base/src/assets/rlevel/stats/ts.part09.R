## GNU's cycle/time lattice exactly — the tsp arrangement exactly as stats arranges.
cycle.default <- function(x, ...) {
    xtsp <- attr(x, "tsp")
    n <- length(x)
    freq <- xtsp[3]
    start <- xtsp[1]
    fract <- round((start - floor(start)) * freq)
    cyc <- ((seq_len(n) - 1 + fract) %% freq) + 1
    tsp(cyc) <- xtsp
    class(cyc) <- "ts"
    cyc
}
time.default <- function(x, offset = 0, ts.eps = getOption("ts.eps"), ...) {
    xtsp <- attr(x, "tsp")
    y <- seq.int(xtsp[1], xtsp[2], length.out = NROW(x)) + offset / xtsp[3]
    if (!is.null(ts.eps) && ts.eps > 0) {
        iy <- round(y)
        nearI <- abs(iy - y) < ts.eps
        y[nearI] <- iy[nearI]
    }
    tsp(y) <- xtsp
    class(y) <- "ts"
    y
}

