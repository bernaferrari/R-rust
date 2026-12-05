# GNU's rle exactly — the run detection where NA comparisons force breaks,
# consecutive missing values forming separate length-one runs.
rle <- function(x) {
    ## GNU's validation exactly — dimensioned or non-atomic input erroring
    ## exactly as rle arranges.
    if (!is.null(dim(x)) || is.list(x))
        stop("'x' must be a vector of an atomic type")
    n <- length(x)
    if (n == 0) return(structure(list(lengths = integer(0), values = x), class = "rle"))
    y <- x[-1] != x[-n]
    i <- c(which(y | is.na(y)), n)
    structure(list(lengths = diff(c(0L, i)), values = x[i]), class = "rle")
}
# GNU's inverse.rle exactly — the repetition arrangement.
inverse.rle <- function(x) {
    rep(x$values, x$lengths)
}
# GNU's print.rle exactly as base/R/rle.R arranges.
print.rle <- function(x, digits = getOption("digits"), prefix = "", ...) {
    if (is.null(digits)) digits <- getOption("digits")
    cat("", "Run Length Encoding\n", "  lengths:", sep = prefix)
    utils::str(x$lengths, ...)
    cat("", "  values :", sep = prefix)
    utils::str(x$values, digits.d = digits, ...)
    invisible(x)
}
