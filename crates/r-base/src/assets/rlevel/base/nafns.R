# GNU's na.fail/na.omit lattice exactly as the missingness arrangements arrange.
na.fail <- function(object, ...) UseMethod("na.fail")
na.fail.default <- function(object, ...) {
    if (any(is.na(object)))
        stop("missing values in object")
    object
}
na.fail.data.frame <- function(object, ...) {
    if (any(is.na(object)))
        stop("missing values in object")
    object
}
na.omit <- function(object, ...) UseMethod("na.omit")
na.omit.default <- function(object, ...) {
    omit <- seq_len(if (is.null(dim(object))) length(object) else dim(object)[1L])[is.na(object)]
    if (length(omit)) object[-omit] else object
}
na.omit.data.frame <- function(object, ...) {
    n <- length(object[[1L]])
    omit <- rep_len(FALSE, n)
    x <- is.na(object)
    for (j in seq_len(ncol(x))) omit <- omit | as.vector(x[, j])
    xx <- object[!omit, , drop = FALSE]
    attr(xx, "na.action") <- structure(seq_len(n)[omit], class = "omit")
    xx
}

