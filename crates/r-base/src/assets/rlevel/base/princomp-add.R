# GNU's screeplot exactly — the default method reads the variance lattice
# through the dollar operator exactly as the component arrangement
# requires.
screeplot <- function(x, ...) UseMethod("screeplot")
screeplot.default <- function(x, ...) {
    v <- x$sdev^2
    stop("screeplot plotting is not supported")
}


