# GNU's as.dist exactly — the lower-triangle extraction exactly as the
# distance lattice arranges.
as.dist <- function(m, ...) {
    # GNU's dist passthrough exactly — a dist object returns unchanged
    # exactly as the arrangement arranges.
    if (inherits(m, "dist")) return(m)
    n <- nrow(m)
    ## GNU's packed ordering is the lower triangle in column-major order;
    # vectorized logical extraction produces exactly that sequence
    # without the quadratic copying loop the naive R spelling creates.
    out <- if (n >= 2L) m[row(m) > col(m)] else numeric(0)
    nm <- rownames(m)
    if (is.null(nm)) nm <- colnames(m)
    if (!is.null(nm)) attr(out, "Labels") <- nm
    attr(out, "Size") <- n
    class(out) <- "dist"
    out
}

