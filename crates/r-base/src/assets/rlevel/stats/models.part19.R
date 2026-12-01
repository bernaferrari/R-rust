formula.default <- function(x, ...) {
    if (!is.null(x$formula)) return(x$formula)
    if (!is.null(x$terms)) return(x$terms)
    NULL
}

