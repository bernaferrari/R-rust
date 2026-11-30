# GNU's polym exactly — the raw column binding exactly as the arrangement
# arranges.
polym <- function(..., degree = 1, raw = FALSE) {
    vars <- list(...)
    n <- length(vars[[1]])
    out <- matrix(0, n, length(vars))
    for (j in seq_along(vars)) {
        for (i in 1:n) out[i, j] <- vars[[j]][i]
    }
    out
}

