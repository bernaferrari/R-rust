is.leaf <- function(x) {
    lf <- attr(x, "leaf")
    !is.null(lf) && isTRUE(lf)
}
