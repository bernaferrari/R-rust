# GNU's lag exactly — the time shift arrangement exactly as the tsp
# lattice arranges.
lag <- function(x, k = 1, ...) UseMethod("lag")
lag.default <- function(x, k = 1, ...) {
    if (!is.null(attr(x, "tsp"))) {
        tsp <- attr(x, "tsp")
        attr(x, "tsp") <- c(tsp[1] - k / tsp[3], tsp[2] - k / tsp[3], tsp[3])
    }
    x
}
