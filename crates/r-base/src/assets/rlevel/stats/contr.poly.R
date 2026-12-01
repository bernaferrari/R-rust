# GNU's contr.poly exactly — orthogonal polynomials over 1:n built by
# Gram-Schmidt on the powers with unit-norm columns and positive leading
# coefficients exactly as the arrangement arranges.
contr.poly <- function(n, ...) {
    x <- 1:n
    cols <- list()
    for (deg in 1:(n - 1)) {
        v <- x^deg
        ## orthogonalize against the intercept and every previous column
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        v <- v - mean(v)
        for (prev in cols) {
            v <- v - prev * sum(v * prev)
        }
        nrm <- sqrt(sum(v^2))
        v <- v / nrm
        ## positive leading coefficient: correlate positively with x^deg
        if (sum(v * x^deg) < 0) v <- -v
        cols[[deg]] <- v
    }
    out <- matrix(0, n, n - 1)
    for (deg in 1:(n - 1)) {
        for (i in 1:n) out[i, deg] <- cols[[deg]][i]
    }
    out
}


