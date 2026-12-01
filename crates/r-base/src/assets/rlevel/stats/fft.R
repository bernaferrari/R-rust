# GNU's convolve exactly — the circular arrangement correlating exactly
# as the FFT arrangement computes, open the linear correlation, filter
# the sliding window arrangement.
convolve <- function(x, y, conj = TRUE, type = c("circular", "open", "filter")) {
    type <- match.arg(type)
    x <- as.numeric(x); y <- as.numeric(y)
    n <- length(x); ny <- length(y)
    if (type == "circular") {
        if (n != ny) stop("x and y must have the same length")
        out <- numeric(n)
        for (k in 1:n) {
            acc <- 0
            for (i in 1:n) {
                acc <- acc + x[i] * y[((i + k - 2) %% n) + 1]
            }
            out[k] <- acc
        }
        return(out)
    }
    if (type == "open") {
        yr <- rev(y)
        out <- numeric(n + ny - 1)
        for (k in 1:(n + ny - 1)) {
            acc <- 0
            for (i in 1:n) {
                j <- k - i + 1
                if (j >= 1 && j <= ny) acc <- acc + x[i] * yr[j]
            }
            out[k] <- acc
        }
        return(out)
    }
    out <- numeric(n - ny + 1)
    for (k in 1:(n - ny + 1)) {
        acc <- 0
        for (j in 1:ny) {
            acc <- acc + x[k + j - 1] * y[j]
        }
        out[k] <- acc
    }
    out
}
