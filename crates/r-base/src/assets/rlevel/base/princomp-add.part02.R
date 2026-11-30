# GNU's loadings exactly — the extraction lattice classed exactly as the
# print arrangement requires.
loadings <- function(x, ...) {
    ld <- x$loadings
    class(ld) <- "loadings"
    ld
}

