# GNU's nextn exactly — the smallest highly-composite length >= n.
nextn <- function(n, factors = c(2, 3, 5)) {
    if (n <= 1) return(as.integer(1))
    best <- -1L
    i <- n
    repeat {
        m <- i
        ok <- TRUE
        for (f in factors) {
            while (m %% f == 0) m <- m %/% f
        }
        if (m == 1) return(as.integer(i))
        i <- i + 1
    }
}

# the multivariate fft exactly as GNU arranges — columnwise complex
# transform with the real input widened
mvfft <- function(x, inverse = FALSE) {
    nr <- nrow(x)
    nc <- ncol(x)
    out <- matrix(complex(real = 0, imaginary = 0), nr, nc)
    for (j in 1L:nc) {
        col <- x[, j]
        if (is.complex(col)) {
            re <- Re(col)
            im <- Im(col)
        } else {
            re <- as.numeric(col)
            im <- rep(0, nr)
        }
        out[, j] <- .fft_c(re, im, inverse)
    }
    out
}

