# GNU's as.dist exactly — the lower-triangle extraction exactly as the
# distance lattice arranges.
as.dist <- function(m, ...) {
    # GNU's dist passthrough exactly — a dist object returns unchanged
    # exactly as the arrangement arranges.
    if (inherits(m, "dist")) return(m)
    n <- nrow(m)
    out <- numeric(0)
    if (n >= 2L) {
        for (j in 1:(n - 1)) {
            for (i in (j + 1):n) {
                out <- c(out, m[i, j])
            }
        }
    }
    nm <- rownames(m)
    if (is.null(nm)) nm <- colnames(m)
    if (!is.null(nm)) attr(out, "Labels") <- nm
    attr(out, "Size") <- n
    class(out) <- "dist"
    out
}

