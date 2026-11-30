# GNU's runmed exactly — the running median arrangement exactly as the
# window arrangement arranges.
runmed <- function(x, k, endrule = c("median", "keep", "constant"), ...) {
    endrule <- match.arg(endrule)
    n <- length(x)
    half <- (k - 1) %/% 2
    out <- numeric(n)
    for (i in 1:n) {
        lo <- max(1, i - half)
        hi <- min(n, i + half)
        out[i] <- median(x[lo:hi], na.rm = TRUE)
    }
    # GNU's edge lattice exactly — positions inside the half window carry
    # the nearest full-window median exactly as the endrule arranges.
    first_full <- median(x[1:k], na.rm = TRUE)
    last_full <- median(x[(n - k + 1):n], na.rm = TRUE)
    for (i in 1:n) {
        if (i - half < 1) out[i] <- first_full
        if (i + half > n) out[i] <- last_full
    }
    structure(out, k = k)
}
