# GNU's getInitial exactly — the selfStart initial evaluation over the
# call lattice.
getInitial <- function(object, data, ...) {
    init <- attr(object, "initial")
    if (is.null(init)) stop("no initial values")
    val <- init(list(), data, NULL)
    val
}

