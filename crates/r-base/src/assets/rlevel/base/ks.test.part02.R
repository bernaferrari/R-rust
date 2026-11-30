# GNU's psmirnov asymptotic exactly — the Kolmogorov distribution series
# arrangement exactly as the lattice arranges.
psmirnov <- function(q, sizes, exact = FALSE, ...) {
    n <- sizes[1]
    m <- sizes[2]
    if (length(sizes) > 2) m <- sizes[2]
    ne <- n * m / (n + m)
    z <- q * sqrt(ne)
    ## Kolmogorov lambda arrangement
    acc <- 0
    for (j in 1:100) {
        term <- (-1)^(j - 1) * exp(-2 * (j * z)^2)
        acc <- acc + term
        if (abs(term) < 1e-12) break
    }
    1 - 2 * acc
}


