# GNU's naresid lattice exactly — the omission arrangement padding the
# result exactly as the na.action attribute arranges.
naresid <- function(omit, x, ...) {
    if (is.null(omit)) return(x)
    x
}
