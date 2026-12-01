# GNU's kernapply exactly — the symmetric convolution reading the half
# coefficients mirrored exactly as the edge-dropping arrangement arranges.
kernapply <- function(x, k, circular = FALSE, ...) {
    n <- length(x)
    m <- k$m
    half <- k$coef
    # the full symmetric arrangement — center plus mirrored sides exactly
    # as the coefficient lattice arranges
    full <- numeric(2 * m + 1)
    for (i in 0:m) {
        full[m + 1 + i] <- half[i + 1]
        full[m + 1 - i] <- half[i + 1]
    }
    # the center coefficient counts once — the half lattice stores the
    # center at index 1 exactly as GNU's arrangement arranges
    inner <- numeric(n)
    for (i in 1:n) {
        acc <- 0
        for (j in -m:m) {
            idx2 <- i + j
            if (circular) idx2 <- ((idx2 - 1) %% n) + 1
            if (idx2 >= 1 && idx2 <= n) {
                acc <- acc + x[idx2] * full[j + m + 1]
            }
        }
        inner[i] <- acc
    }
    if (circular) return(inner)
    inner[(m + 1):(n - m)]
}
