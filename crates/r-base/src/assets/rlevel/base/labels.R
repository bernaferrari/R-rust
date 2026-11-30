# GNU's labels exactly — the names lattice exactly as the arrangement
# arranges.
labels <- function(object, ...) UseMethod("labels")
labels.default <- function(object, ...) {
    n <- names(object)
    if (!is.null(n)) return(n)
    if (length(object) > 0) return(as.character(seq_along(object)))
    NULL
}

