# R's fft exactly — numeric input gains zero imaginary parts, the inverse
# flag flips the exponential sign with no scaling either direction.
fft <- function(z, inverse = FALSE) {
    if (is.complex(z)) {
        re <- Re(z)
        im <- Im(z)
    } else {
        re <- as.numeric(z)
        im <- rep(0, length(z))
    }
    .fft_c(re, im, inverse)
}


