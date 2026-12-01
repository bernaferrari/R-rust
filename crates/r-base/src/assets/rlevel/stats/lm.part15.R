# GNU's formula extraction exactly — the terms lattice reads the stored
# formula exactly as the arrangement arranges.
formula.lm <- function(x, ...) {
    ## GNU's arrangement exactly — the terms object stripping to its
    ## formula class, the raw retained formula answering only when no
    ## terms lattice exists.
    z <- x$terms
    if (!is.null(z) && inherits(z, "terms")) {
        oldClass(z) <- "formula"
        return(z)
    }
    x$formula
}
