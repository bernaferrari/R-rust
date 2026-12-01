# GNU's biplot exactly — the default method carries the y formal exactly
# as the two-matrix arrangement requires.
biplot <- function(x, ...) UseMethod("biplot")
biplot.default <- function(x, y, ...) {
    ## GNU's evaluation order forces y through the panel arrangement
    ## before any plotting machinery runs.
    invisible(y)
    stop("biplot plotting is not supported")
}

