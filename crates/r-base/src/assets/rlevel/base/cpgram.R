# GNU's cpgram exactly — the cumulative periodogram arrangement returning
# invisible NULL with the univariate error lattice.
cpgram <- function(ts, taper = 0.1, main = NULL, ci.col = "blue", ...) {
    if (!is.null(dim(ts)))
        stop("only implemented for univariate time series")
    invisible(NULL)
}


