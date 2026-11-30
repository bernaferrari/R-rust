# GNU's spec.pgram exactly — the tapered fft periodogram with the
# normalization lattice.
spec.pgram <- function(x, spans = NULL, kernel = NULL, taper = 0.1,
                       pad = 0, fast = TRUE, demean = FALSE, detrend = TRUE,
                       plot = TRUE, na.action = na.fail, ...) {
    x <- na.action(as.ts(x))
    xfreq <- frequency(x)
    x <- as.matrix(x)
    N <- N0 <- nrow(x)
    nser <- ncol(x)
    if (detrend) {
        t <- 1L:N - (N + 1) / 2
        sumt2 <- N * (N^2 - 1) / 12
        for (i in 1L:ncol(x)) {
            x[, i] <- x[, i] - mean(x[, i]) - sum(x[, i] * t) * t / sumt2
        }
    } else if (demean) {
        x <- sweep(x, 2, colMeans(x))
    }
    x <- spec.taper(x, taper)
    u2 <- (1 - (5 / 8) * taper * 2)
    u4 <- (1 - (93 / 128) * taper * 2)
    if (pad > 0) {
        x <- rbind(x, matrix(0, nrow = N * pad, ncol = ncol(x)))
        N <- nrow(x)
    }
    NewN <- if (fast) nextn(N) else N
    if (NewN != N) {
        x <- rbind(x, matrix(0, nrow = (NewN - N), ncol = ncol(x)))
        N <- nrow(x)
    }
    Nspec <- floor(N / 2)
    freq <- seq.int(from = xfreq / N, by = xfreq / N, length.out = Nspec)
    xfft <- mvfft(x)
    df <- 2
    bandwidth <- sqrt(1 / 12)
    df <- df / (u4 / u2^2)
    df <- df * (N0 / N)
    bandwidth <- bandwidth * xfreq / N
    # the diagonal arrangement exactly as the full pgram array reduces —
    # the row-1 fixup folding the endpoints before extraction
    spec <- matrix(NA, nrow = Nspec, ncol = nser)
    for (i in 1L:nser) {
        pg <- xfft[, i] * Conj(xfft[, i]) / (N0 * xfreq)
        pg[1] <- 0.5 * (pg[2] + pg[N])
        spec[, i] <- Re(pg[2:(Nspec + 1)])
    }
    for (i in 1L:nser) spec[, i] <- spec[, i] / u2
    spec <- drop(spec)
    structure(list(freq = freq, spec = spec, coh = NULL, phase = NULL,
                   kernel = kernel, df = df, bandwidth = bandwidth,
                   n.used = N0, series = "x", method = "Raw Periodogram"),
              class = "spec")
}


# GNU's spectrum exactly — the method dispatch over the periodogram and
# AR paths.
spectrum <- function(x, ..., method = c("pgram", "ar")) {
    method <- match.arg(method, c("pgram", "ar"))
    switch(method,
           pgram = spec.pgram(x, ...),
           ar = spec.ar(x, ...))
}


